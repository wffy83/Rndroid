// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original lazy mLayoutInsets and distinct View/ViewGroup compute bodies.
use super::*;
use crate::native_graphics_drawable::Insets;

impl View {
    /// Original getOpticalInsets on this same complete allocation.
    pub fn get_optical_insets(&self) -> Result<Insets, CallbackFailure> {
        let receiver = self.original_allocation_for_rtl()?;
        self.get_optical_insets_for(receiver.as_ref())
    }
    /// Original explicit assignment, including null to force the next compute.
    /// No background/cache invalidation or requestLayout is added.
    pub fn set_optical_insets(&self, insets: Option<Insets>) {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout_insets = insets;
    }
    pub(super) fn get_optical_insets_for(&self, receiver: &dyn ViewObject)
        -> Result<Insets, CallbackFailure> {
        if let Some(insets) = self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout_insets {
            return Ok(insets);
        }
        let insets = match receiver.inherited_group() {
            Some(group) => group.compute_optical_insets()?,
            None => match self.background() {
                Some(background) => unsafe { construction::with_drawable(&background,
                    |drawable| drawable.get_optical_insets()) }?,
                None => Insets::default(),
            },
        };
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout_insets = Some(insets);
        Ok(insets)
    }
}
impl ViewGroup {
    /// Original isLayoutModeOptical reads mLayoutMode directly. It does not
    /// run getLayoutMode's lazy inheritance or modify the explicit-mode flag.
    pub fn is_layout_mode_optical(&self) -> bool {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout_mode == 1
    }
    fn compute_optical_insets(&self) -> Result<Insets, CallbackFailure> {
        if !self.is_layout_mode_optical() { return Ok(Insets::default()); }
        let mut result = Insets::default();
        let mut index = 0;
        while index < self.child_count() {
            self.with_child_at(index, |child| {
                let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let view = child.inherited_view();
                if view.visibility() == 0 {
                    // with_child_at already retains the actual child through its drawable query.
                    let insets = view.get_optical_insets_for(child.as_ref())?;
                    result.left = result.left.max(insets.left);
                    result.top = result.top.max(insets.top);
                    result.right = result.right.max(insets.right);
                    result.bottom = result.bottom.max(insets.bottom);
                }
                Ok(())
            })?;
            index += 1;
        }
        Ok(result)
    }
}
