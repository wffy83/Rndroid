// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Lifetime of a View used as the original unkeyed tag of another View.
use super::{object_owner::check_ui_owner, tag::StoredTag, View, ViewBinding, ViewReference,
    ViewWeakBinding};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

#[derive(Clone)]
pub(super) enum ViewTagTarget {
    Member(ViewBinding),
    BackReference(ViewWeakBinding),
}

impl ViewTagTarget {
    pub(super) fn capture(host: &View, target: ViewReference) -> Result<Self, CallbackFailure> {
        check_ui_owner(target.view())?;
        let binding = target.inward_binding();
        // A group can acquire descendants after this tag is written. Retain
        // its identity as a back-reference without making a future child
        // insertion depend on inspecting or changing arbitrary tags.
        if target.allocation()?.inherited_group().is_some() || reaches(host, binding.inherited_view()) {
            Ok(Self::BackReference(binding.weak_binding()))
        } else {
            Ok(Self::Member(binding))
        }
    }

    pub(super) fn reference(&self) -> Result<Option<(Reference, usize)>, CallbackFailure> {
        let binding = match self {
            Self::Member(view) => view.clone(),
            Self::BackReference(view) => {
                let Some(view) = view.binding() else { return Ok(None); };
                view
            }
        };
        check_ui_owner(binding.inherited_view())?;
        let identity = Arc::as_ptr(binding.inherited_view()) as usize;
        Ok(Some((binding.rooted()?.as_reference(), identity)))
    }
}

// The only strong outgoing View-tag edges end at non-groups. They cannot
// reach the host through children, and existing tag chains are acyclic.
fn reaches(host: &View, start: &Arc<View>) -> bool {
    let mut current = start.clone();
    loop {
        if std::ptr::eq(Arc::as_ref(&current), host) {
            return true;
        }
        let next = {
            let fields = current.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &fields.tag {
                Some(StoredTag::View(ViewTagTarget::Member(view))) => view.inherited_view().clone(),
                _ => return false,
            }
        };
        current = next;
    }
}
