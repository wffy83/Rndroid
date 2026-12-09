// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! View.setFlags uses the original changed-bit predicates, not an attached-view prohibition.
use super::*;
use std::sync::atomic::Ordering;

impl View {
    /// Original setFlags commit and ordered suffixes on this same hierarchy allocation.
    /// # Safety
    /// Retain the actual View/Context/component on its serialized calling owner through
    /// callbacks. Positive unpaired consumers fail at their original branch, not on parenthood.
    pub unsafe fn set_flags(&self, flags: i32, mask: i32) -> Result<(), CallbackFailure> {
        self.set_flags_with_focus(flags, mask,
            &|| Ok(self.inherited_view().reference()?.allocation()?.has_focus()), &|| self.request_layout())
    }

    // The same receiver's selected functional source supplies synchronous
    // callbacks. The focus query remains lazy at the original branch.
    pub(super) unsafe fn set_flags_in_read(&self, flags: i32, mask: i32,
        read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if !std::ptr::eq(read.view(), self) {
            return Err(construction::unpaired("setFlags read names another actual View"));
        }
        self.set_flags_with_focus(flags, mask, &|| Ok(read.receiver.allocation()?.has_focus()),
            &|| self.request_layout_in_read(read))
    }

    pub(super) unsafe fn set_constructor_flags(&self, flags: i32, mask: i32,
        methods: Option<&dyn ViewConstructorOverrides>) -> Result<(), CallbackFailure> {
        self.set_flags_with_focus(flags, mask, &|| match methods {
            Some(methods) => methods.has_focus(self),
            None => Ok(self.is_focused()),
        }, &|| self.request_layout())
    }

    unsafe fn set_flags_with_focus(&self, flags: i32, mask: i32,
        has_focus: &dyn Fn() -> Result<bool, CallbackFailure>,
        request_layout: &dyn Fn() -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        let context = self.context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let accessibility = context.accessibility_enabled()?;
        let old_include = accessibility && self.include_for_accessibility_events()?;
        let (old, mut changed, private_flags, auto_changed) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let old = fields.view_flags;
            fields.view_flags = (old & !mask) | (flags & mask);
            let mut changed = fields.view_flags ^ old;
            if changed == 0 { return Ok(()); }
            let private_flags = fields.private_flags;
            let mut auto_changed = 0;
            if fields.view_flags & 0x10 != 0 && changed & (0x11 | 0x4000) != 0 {
                let new_focus = if fields.view_flags & 0x4000 != 0 { 1 } else { 0 };
                fields.view_flags = (fields.view_flags & !1) | new_focus;
                auto_changed = (old & 1) ^ new_focus;
                changed = (changed & !1) | auto_changed;
            }
            (old, changed, private_flags, auto_changed)
        };
        let mut notify_focus = false;
        if changed & 1 != 0 && private_flags & 0x10 != 0 {
            if old & 1 != 0 && private_flags & 2 != 0 {
                self.clear_focus_and_parent_cluster()?;
            } else if old & 1 == 0 && private_flags & 2 == 0 && self.parent()?.is_some() {
                if compatibility::auto_focus_off_ui_thread() && auto_changed != 0
                    && self.view_root()?.is_some() {
                    return Err(construction::unpaired("setFlags auto focus original Root thread query"));
                }
                notify_focus = self.can_take_focus();
            }
        }
        let visibility = flags & 0x0c;
        if visibility == 0 && changed & 0x0c != 0 {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags |= 0x20;
            self.invalidate_detached(true, true)?;
            self.need_global_attributes_update(true);
            notify_focus = self.has_size();
        }
        if changed & 0x20 != 0 {
            if self.is_enabled() { notify_focus = self.can_take_focus(); }
            else if self.is_focused() {
                self.reference()?.allocation()?.clear_focus()?;
            }
        }
        if notify_focus && self.parent()?.is_some() {
            self.parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.focusable_view_available(&self.reference()?)?;
        }
        if changed & 8 != 0 {
            self.need_global_attributes_update(false);
            request_layout()?;
            if self.visibility() == 8 {
                if has_focus()? {
                    self.clear_focus_and_parent_cluster()?;
                }
                self.clear_accessibility_focus()?;
                self.destroy_flag_drawing_cache()?;
                if let Some(group) = self.parent()?.and_then(|parent| parent.inherited_group()) {
                    group.view.invalidate()?;
                }
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags |= 0x20;
            }
            if let Some(info) = self.attach_info() {
                info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_visibility_changed = true;
            }
        }
        if changed & 4 != 0 {
            self.need_global_attributes_update(false);
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags |= 0x20;
            if self.visibility() == 4 && !self.is_original_root_view()? {
                if has_focus()? {
                    self.clear_focus_and_parent_cluster()?;
                }
                self.clear_accessibility_focus()?;
            }
            if let Some(info) = self.attach_info() {
                info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_visibility_changed = true;
            }
        }
        if changed & 0x0c != 0 {
            if visibility != 0 && self.attach_info().is_some() {
                self.cleanup_draw()?;
            }
            if let Some(parent) = self.parent()? {
                if let Some(group) = parent.inherited_group() {
                    group.child_visibility_changed(visibility)?;
                    group.view.invalidate()?;
                } else {
                    self.with_physical_receiver(|child| parent.invalidate_child_nullable(child, None))?;
                }
            }
            if self.attach_info().is_some() {
                let own = self.inherited_view().reference()?;
                own.with_read(|read| own.allocation()?.dispatch_visibility_changed(read, visibility, read))?;
                if let Some(parent) = self.parent()? {
                    if self.window_visibility()? == 0
                        && parent.inherited_group().map_or(Ok(true), |group| group.view.is_shown())? {
                        own.with_read(|read| own.allocation()?.dispatch_visibility_aggregated(visibility == 0, Some(read)))?;
                    }
                }
                self.notify_flag_subtree(old & 0x0c == 0)?;
            }
        }
        if changed & 0x0002_0000 != 0 { self.destroy_flag_drawing_cache()?; }
        if changed & 0x8000 != 0 {
            self.destroy_flag_drawing_cache()?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags &= !0x8000;
            self.invalidate_parent_caches()?;
        }
        if changed & 0x0018_0000 != 0 {
            self.destroy_flag_drawing_cache()?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags &= !0x8000;
        }
        if changed & 0x80 != 0 {
            {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if fields.view_flags & 0x80 != 0 && fields.background.is_none()
                    && fields.default_focus_highlight.is_none()
                    && fields.foreground_info.as_ref().map_or(true, |foreground| foreground.drawable.is_none()) {
                    fields.private_flags |= 0x80;
                } else { fields.private_flags &= !0x80; }
            }
            request_layout()?;
            self.invalidate_detached(true, true)?;
        }
        if changed & 0x0400_0000 != 0 {
            if let (Some(parent), Some(info)) = (self.parent()?, self.attach_info()) {
                if !info.recompute_global_attributes.load(Ordering::Relaxed) {
                    self.with_physical_receiver(|view| parent.recompute_view_attributes(view))?;
                }
            }
        }
        if accessibility {
            // Original pane visibility was already reported by aggregated
            // visibility; do not emit a second visibility-only state change.
            if self.is_accessibility_pane() { changed &= !0x0c; }
            // Re-read inclusion at its original suffix after callbacks above.
            if changed & (1 | 0x0c | 0x4000 | 0x0020_0000 | 0x0080_0000) != 0 {
                if old_include != self.include_for_accessibility_events()? {
                    self.notify_subtree_accessibility_state_changed()?;
                } else { self.notify_accessibility_state_changed(0)?; }
            } else if changed & 0x20 != 0 {
                self.notify_accessibility_state_changed(0)?;
            }
        }
        Ok(())
    }

    fn notify_flag_subtree(&self, by_parent: bool) -> Result<(), CallbackFailure> {
        if !by_parent { return self.notify_subtree_accessibility_state_changed(); }
        if !self.accessibility_enabled_for_event()? { return Ok(()); }
        if let Some(parent) = self.accessibility_parent()? {
            if parent.is_shown()? { return parent.notify_subtree_accessibility_state_changed(); }
        }
        Ok(())
    }
    pub(super) fn destroy_flag_drawing_cache(&self) -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(bitmap) = fields.drawing_cache.take() { bitmap.recycle(); }
        if let Some(bitmap) = fields.unscaled_drawing_cache.take() { bitmap.recycle(); }
        Ok(())
    }
    fn is_original_root_view(&self) -> Result<bool, CallbackFailure> {
        if let Some(info) = self.attach_info() {
            let (present, root) = {
                let fields = info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.root_view.is_some(), fields.root_view.as_ref().and_then(super::ViewWeakBinding::binding))
            };
            if present {
                let root = root.ok_or_else(|| construction::unpaired("actual AttachInfo root View retired"))?;
                // Original identity comparison has no virtual call or escape.
                return Ok(Arc::ptr_eq(root.inherited_view(), &self.inherited_view()));
            }
        }
        let mut parent = self.parent()?;
        while let Some(group) = parent.and_then(|parent| parent.inherited_group()) {
            if !Arc::ptr_eq(&group.view, &self.inherited_view()) { return Ok(false); }
            parent = group.view.parent()?;
        }
        Ok(true)
    }
}
