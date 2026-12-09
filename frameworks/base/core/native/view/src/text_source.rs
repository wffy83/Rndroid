// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Same View constructor's inward text-watcher/editor source. This is not a
//! new callback ABI or object registry; outward roots use existing ViewReference.
use super::{View, ViewObject, ReleasedViewAllocation};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Weak};

/// Weak resident edges to the SAME constructor-issued complete View allocation
/// and its inherited base. It never owns an escaped Context/APP lease inward.
#[derive(Clone)]
pub struct InwardViewSource { view: Weak<View>, allocation: Weak<dyn ViewObject> }
impl InwardViewSource {
    /// Acquire the SAME actual full allocation plus original Context/APP/code.
    /// An expired whole object is None; a live Context/root error remains its
    /// actual owned CallbackFailure, not false or a replacement Application.
    pub fn rooted(&self) -> Result<Option<Reference>, CallbackFailure> {
        let Some(allocation) = self.allocation.upgrade() else { return Ok(None); };
        let view = self.view.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedViewAllocation))?;
        if !Arc::ptr_eq(&view, &allocation.inherited_view()) {
            return Err(CallbackFailure::new(ReleasedViewAllocation));
        }
        let reference = view.reference_with_allocation(Some(allocation))?;
        Ok(Some(reference.as_reference()))
    }
}
impl View {
    /// Original inner text/Editor/watcher resident source. The constructor can
    /// pass its own Weak complete allocation inside Arc::new_cyclic, BEFORE a
    /// later bind_allocation publication; no strong reference is taken here.
    /// # Safety
    /// allocation is THIS constructor's actual complete object with this SAME
    /// inherited View. It cannot be a surrogate base, unrelated object or image.
    pub unsafe fn inward_source_binding(self: &Arc<Self>, allocation: Weak<dyn ViewObject>)
        -> InwardViewSource {
        InwardViewSource { view: Arc::downgrade(self), allocation }
    }
}
