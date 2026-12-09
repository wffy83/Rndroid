// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ThreadedRenderer.java
// Copyright (C) 2013 The Android Open Source Project

//! Same ThreadedRenderer strong field reference. This leaf has neither View
//! dependencies nor copied renderer/staging/Context authority.
use std::{any::Any, sync::Arc};

/// Strong field reference to the same original ThreadedRenderer allocation.
#[derive(Clone)]
pub struct ThreadedRendererReference(Arc<dyn Any + Send + Sync>);
impl ThreadedRendererReference {
    /// Adopts an independently owned lease of the actual renderer allocation.
    /// # Safety
    /// instance is the actual completed ThreadedRenderer allocation, not a
    /// projection or an unrelated object. Its original main-owner contract is
    /// required separately for every staging/virtual operation.
    pub unsafe fn from_original(instance: Arc<dyn Any + Send + Sync>) -> Self { Self(instance) }
    /// Borrows that same allocation; only its original owner may interpret it.
    pub fn original_instance(&self) -> &Arc<dyn Any + Send + Sync> { &self.0 }
}
