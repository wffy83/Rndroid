// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/PendingInsetsController.java
// Copyright (C) 2019 The Android Open Source Project

//! Inward/escaping references of the original PendingInsetsController, without
//! importing View/InsetsController or copying either class's fields.
use std::{any::Any, sync::Arc};

/// Strong reference to that exact original pending controller allocation.
#[derive(Clone)]
pub struct PendingInsetsControllerReference(Arc<dyn Any + Send + Sync>);
impl PendingInsetsControllerReference {
    /// # Safety
    /// `instance` is the actual PendingInsetsController from its original owner,
    /// not an unrelated object or a clone of its mutable fields. This lease's
    /// final release must be supported on every permitted retaining thread.
    pub unsafe fn from_original_instance(instance: Arc<dyn Any + Send + Sync>) -> Self {
        Self(instance)
    }
    /// Borrows the same original allocation; only its owner may interpret its type.
    pub fn original_instance(&self) -> &Arc<dyn Any + Send + Sync> { &self.0 }
    /// Original object identity, not equality of pending requests/state.
    pub fn is_same_instance(&self, other: &Self) -> bool {
        std::ptr::eq(Arc::as_ptr(&self.0).cast::<()>(), Arc::as_ptr(&other.0).cast::<()>())
    }
}
