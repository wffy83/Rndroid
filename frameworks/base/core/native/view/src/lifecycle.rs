// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View attach prefix and its selected default callbacks. The actual
//! class receiver survives through this call; field guards never cover a View,
//! Context or Drawable callback. Unpaired positive operations remain errors.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{accessibility_node_id, construction, View, ViewObject, ViewReadLoan, ViewReference};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, Looper, MessageOptions,
    TypedEventDispatcher};
use std::sync::{Arc, atomic::{AtomicI32, Ordering}};

// Original View.sNextAccessibilityViewId, initially zero. This counter is not
// the separate AccessibilityNodeIdManager's weak registration table.
static NEXT_ACCESSIBILITY_VIEW_ID: AtomicI32 = AtomicI32::new(0);
const PFLAG_CANCEL_NEXT_UP_EVENT: i32 = 0x0400_0000;
const PFLAG_DRAWING_CACHE_VALID: i32 = 0x0000_8000;
const PFLAG3_TEMPORARY_DETACH: i32 = 0x0200_0000;
const PFLAG3_AUTOFILLID_EXPLICITLY_SET: i32 = 0x4000_0000;

impl ViewReference {
    pub(crate) fn dispatch_start_temporary_detach(&self) -> Result<(), CallbackFailure> {
        super::object_owner::check_ui_owner(self.view())?;
        let receiver = self.allocation()?;
        self.with_read(|read| unsafe { receiver.dispatch_start_temporary_detach(read) })
    }

    pub(crate) fn dispatch_finish_temporary_detach(&self) -> Result<(), CallbackFailure> {
        super::object_owner::check_ui_owner(self.view())?;
        let receiver = self.allocation()?;
        self.with_read(|read| unsafe { receiver.dispatch_finish_temporary_detach(read) })
    }

    pub(crate) fn clear_recycled_accessibility_delegate(&self) -> Result<(), CallbackFailure> {
        super::object_owner::check_ui_owner(self.view())?;
        // Same virtual delegate setter, including any application override.
        unsafe { self.view().set_accessibility_delegate(None, false) }
    }
}

impl View {
    pub(super) unsafe fn dispatch_start_temporary_detach_super(
        &self, receiver: &dyn ViewObject, read: &ViewReadLoan<'_>,
    ) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3 |= PFLAG3_TEMPORARY_DETACH;
        self.notify_autofill_enter_exit(receiver, false)?;
        self.notify_content_capture_appearance(false)?;
        receiver.on_start_temporary_detach(read)
    }

    pub(super) unsafe fn on_start_temporary_detach_super(
        &self, receiver: &dyn ViewObject, read: &ViewReadLoan<'_>,
    ) -> Result<(), CallbackFailure> {
        self.remove_unset_press_callback_in_read(receiver, read)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags |= PFLAG_CANCEL_NEXT_UP_EVENT;
        Ok(())
    }

    pub(super) unsafe fn dispatch_finish_temporary_detach_super(
        &self, receiver: &dyn ViewObject, read: &ViewReadLoan<'_>,
    ) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3 &= !PFLAG3_TEMPORARY_DETACH;
        receiver.on_finish_temporary_detach(read)?;
        if receiver.has_window_focus()? && receiver.has_focus() {
            self.notify_focus_change_to_ime(true)?;
        }
        self.notify_autofill_enter_exit(receiver, true)?;
        self.notify_content_capture_appearance(true)
    }

    pub(crate) fn reset_subtree_autofill_ids(receiver: &dyn ViewObject) -> Result<(), CallbackFailure> {
        let view = receiver.inherited_view();
        let id = view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).autofill_view_id;
        if id != -1 {
            let tag = if crate::native_log_output::is_loggable("View.ContentCapture", 2) {
                Some("View.ContentCapture")
            } else if crate::native_log_output::is_loggable("View.Autofill", 2) {
                Some("View.Autofill")
            } else {
                None
            };
            if let Some(tag) = tag {
                crate::native_log_output::verbose(crate::native_log_output::MAIN, tag, &format!("resetAutofillId() for {id}"));
            }
            let retired = {
                let mut fields = view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.autofill_view_id = -1;
                fields.private_flags3 &= !PFLAG3_AUTOFILLID_EXPLICITLY_SET;
                fields.autofill_id.take()
            };
            drop(retired);
        }
        if let Some(group) = receiver.inherited_group() {
            group.reset_subtree_autofill_ids()?;
        }
        Ok(())
    }

    pub(crate) fn set_drawing_cache_background_color(&self, color: i32) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if color != fields.drawing_cache_background_color {
            fields.drawing_cache_background_color = color;
            fields.private_flags &= !PFLAG_DRAWING_CACHE_VALID;
        }
    }
}

use crate::native_autofill_manager_reference::AutofillView as AutofillViewGetters;
struct AutofillView<'a, O: ViewObject + ?Sized> { view: &'a View, receiver: &'a O }
impl<O: ViewObject + ?Sized> AutofillViewGetters for AutofillView<'_, O> {
    fn autofill_type(&self) -> Result<i32, CallbackFailure> { self.receiver.get_autofill_type() }
    fn important_for_autofill(&self) -> Result<bool, CallbackFailure> { self.view.autofill_important() }
    fn is_edit_text(&self) -> bool { self.receiver.text_view_superclass().map_or(false, |text| text.autofill_is_edit_text()) }
    fn min_lines(&self) -> i32 { self.receiver.text_view_superclass().map_or(-1, |text| text.autofill_min_lines()) }
    fn ime_options(&self) -> i32 { self.receiver.text_view_superclass().map_or(0, |text| text.autofill_ime_options()) }
    fn is_platform_widget(&self) -> bool { self.receiver.is_platform_autofill_widget() }
    fn autofill_id(&self) -> Result<Arc<crate::native_autofill_id::AutofillId>, CallbackFailure> { self.view.get_autofill_id() }
    fn is_credential(&self) -> bool {
        self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags4 & 0x0002_0000 != 0
    }
    fn autofill_hints(&self) -> Option<crate::native_autofill_manager_reference::AutofillHints> {
        self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).autofill_hints.clone()
    }
    fn eligible_for_automatic_start(&self) -> Result<bool, CallbackFailure> {
        let Some(text) = self.receiver.text_view_superclass().filter(|text| text.autofill_is_edit_text())
            else { return Ok(false); };
        if text.autofill_text_is_empty()? || self.view.is_focused() || !self.important_for_autofill()?
            || !self.view.is_laid_out() {
            return Ok(false);
        }
        // This private facet is invoked on the actual attached View owner by
        // the visibility callback, which keeps its complete source alive.
        unsafe { self.view.autofill_visible_to_user(self.receiver) }
    }
}

struct AutofillVisibility {
    view: super::ViewReference,
    manager: crate::native_autofill_manager_reference::AutofillManagerReference,
}

struct AutofillVisibilityDispatch;
impl TypedEventDispatcher<AutofillVisibility> for AutofillVisibilityDispatch {
    fn dispatch(&self, _: AutofillVisibility) { unreachable!("fallible Autofill visibility callback") }

    fn try_dispatch(&self, action: AutofillVisibility) -> Result<(), CallbackFailure> {
        let view = action.view.view();
        let receiver = action.view.allocation()?;
        let visible = receiver.is_shown()?;
        action.manager.notify_visibility_changed(&AutofillView { view, receiver: receiver.as_ref() }, visible)
    }
}

impl View {
    /// Original resetDisplayList: discard this same node, then read/discard the
    /// then-current optional background node. No View field loan spans HWUI work.
    unsafe fn reset_display_list(&self) -> Result<(), CallbackFailure> {
        let node = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).render_node.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        node.discard_display_list()?;
        let background = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .background_render_node.clone();
        if let Some(background) = background { background.discard_display_list()?; }
        Ok(())
    }

    /// Shared original cleanupDraw for visibility loss and internal detachment.
    /// The live whole View and Root outlast queue cancellation and final release
    /// of the queued View/component roots; only their original object identity
    /// crosses this synchronous Rust facet, never an SDK retain/release bridge.
    pub(super) unsafe fn cleanup_draw(&self) -> Result<(), CallbackFailure> {
        self.reset_display_list()?;
        if let Some(info) = self.attach_info() {
            let root = info.view_root.rooted().ok_or_else(|| construction::unpaired("View cleanup lost original Root"))?.into_owned()?;
            let view = self.inherited_view().reference()?;
            root.cancel_invalidate(view.object_token()?)?;
        }
        Ok(())
    }

    #[inline(always)]
    pub(super) unsafe fn dispatch_detached_from_window_super<O: ViewObject + ?Sized>(&self,
        receiver: &O, read: &super::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.dispatch_detached_from_window_super_shared(receiver.as_view_object(), read)
    }
    #[inline(never)]
    unsafe fn dispatch_detached_from_window_super_shared(&self,
        receiver: &dyn ViewObject, read: &super::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let info = read.attach_read()?;
        if let Some(info) = &info {
            let visibility = info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window_visibility;
            if visibility != 8 {
                receiver.on_window_visibility_changed(8)?;
                if self.is_shown()? { receiver.on_visibility_aggregated(false)?; }
            }
        }
        receiver.on_detached_from_window_in_read(read)?;
        receiver.on_detached_from_window_internal_in_read(read)?;
        if let Some(info) = &info {
            info.view_root.rooted().ok_or_else(|| construction::unpaired("detaching View lost original Root"))?.into_owned()?
                .on_view_detached_from_window(&self.inherited_view().reference()?.as_reference())?;
        }
        self.dispatch_attach_listeners(false)?;
        let scroll_added = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags & 0x100000 != 0;
        if scroll_added {
            let current = self.attach_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let same = self.inherited_view().reference()?;
            current.remove_scroll_container(same.view())?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags &= !0x100000;
        }
        self.notify_content_capture_appearance(false)?;
        self.publish_attach_info(None)?;
        if let Some(overlay) = self.existing_overlay() {
            unsafe { overlay.detach()? };
        }
        self.notify_autofill_enter_exit(receiver, false)?;
        // Original collectPreferKeepClearRects has the actual empty input here;
        // setPreferKeepClear and rect registration are separate unreached producers.
        Ok(())
    }

    /// Original internal cleanup after the subclass's protected detach override.
    /// # Safety
    /// Same serialized main hierarchy and all real drawing/animation callback roots.
    #[inline(always)]
    pub unsafe fn on_detached_from_window_internal_super<O: ViewObject + ?Sized>(&self,
        receiver: &O, read: &super::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.on_detached_from_window_internal_super_shared(receiver.as_view_object(), read)
    }
    #[inline(never)]
    unsafe fn on_detached_from_window_internal_super_shared(&self,
        receiver: &dyn ViewObject, read: &super::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.private_flags &= !0x04000000;
            fields.private_flags3 &= !(0x04 | 0x02000000);
        }
        self.remove_unset_press_callback_in_read(receiver, read)?;
        self.remove_long_press_callback_in_read(read)?;
        self.remove_click_callback_in_read(read)?;
        unsafe { self.clear_accessibility_throttles()?; }
        self.stop_nested_scroll()?;
        receiver.jump_drawables_to_current_state(None)?;
        // Original destroyDrawingCache precedes cleanupDraw. A positive
        // unpaired software-cache producer must not be reported as recycled.
        self.destroy_flag_drawing_cache()?;
        self.cleanup_draw()?;
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_animation.take();
        drop(retired);
        unsafe { self.dismiss_tooltip_and_remove_callbacks()?; }
        accessibility_node_id::initialize();
        accessibility_node_id::unregister(receiver.get_accessibility_view_id());
        let background = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.accessibility_id_registered = false;
            fields.background_render_node.clone()
        };
        if let Some(background) = background { background.force_end_animators(); }
        let node = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).render_node.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        node.force_end_animators();
        Ok(())
    }

    pub(crate) fn accessibility_view_id(&self) -> i32 {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.accessibility_view_id == -1 {
            fields.accessibility_view_id = NEXT_ACCESSIBILITY_VIEW_ID.fetch_add(1, Ordering::Relaxed);
        }
        fields.accessibility_view_id
    }

    #[inline(always)]
    pub(super) unsafe fn dispatch_attached_to_window_super<O: ViewObject + ?Sized>(&self,
        receiver: &O, info: &Arc<super::AttachInfo>, visibility: i32, read: &super::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.dispatch_attached_to_window_super_shared(receiver.as_view_object(), info, visibility, read)
    }
    #[inline(never)]
    unsafe fn dispatch_attached_to_window_super_shared(&self,
        receiver: &dyn ViewObject, info: &Arc<super::AttachInfo>, visibility: i32, read: &super::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let info = info.clone();
        self.publish_attach_info(Some(info.clone()))?;
        let _attach_pair = read.attach_read()?.expect("same Ai just published without callback");
        if let Some(overlay) = self.existing_overlay() {
            unsafe { overlay.attach(&info, visibility)? };
        }
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.window_attach_count = fields.window_attach_count.wrapping_add(1);
            fields.private_flags |= 0x400;
        }
        let floating = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .floating_tree_observer.clone();
        if let Some(floating) = floating {
            let source = crate::native_view_tree_observer::ViewTreeObserver::escaping(floating)?;
            let target = self.observer_in_read(read)?;
            target.read()?.merge(&source.read()?)?;
            let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .floating_tree_observer.take();
            drop(retired);
        }
        // mFrameMetricsObservers has no selected registration producer and is
        // the actual constructor-null field, not a constructed empty observer.
        let scroll_container = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags & 0x80000 != 0;
        if scroll_container {
            let current = self.attach_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let same_view = read.receiver.receiver.clone();
            current.add_scroll_container(same_view)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .private_flags |= 0x100000;
        }
        let has_pending = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).run_queue.is_some();
        if has_pending {
            let pending = self.queue_in_read(read)?;
            let root = info.view_root.rooted().ok_or_else(|| construction::unpaired("attaching View lost original Root"))?.into_owned()?;
            pending.execute_actions(Some(&root.handler()?))?;
            self.clear_run_queue()?;
        }
        let current = self.attach_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.perform_collect_view_attributes(&current, visibility);
        receiver.on_attached_to_window_in_read(read)?;
        self.dispatch_attach_listeners(true)?;
        let window_visibility = info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_visibility;
        if window_visibility != 8 {
            receiver.on_window_visibility_changed(window_visibility)?;
            if self.is_shown()? { receiver.on_visibility_aggregated(window_visibility == 0)?; }
        }
        // Native overrides only borrow this same already-complete receiver.
        // A real foreign override roots changed/receiver itself before it can
        // store either value.
        receiver.on_visibility_changed(read, visibility)?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags & 0x400 != 0 { receiver.refresh_drawable_state_in_source(Some(read))?; }
        self.need_global_attributes_update(false);
        self.notify_autofill_enter_exit(receiver, true)?;
        self.notify_content_capture_appearance(true)?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).should_fake_focus {
            self.get_view_root_impl()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .dispatch_compat_fake_focus()?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).should_fake_focus = false;
        }
        Ok(())
    }

    /// Actual View superclass, including its original weak registration.
    /// # Safety
    /// The receiver is this same whole View allocation on its original main owner.
    /// Retain its hierarchy and component/code through virtual callbacks, weak
    /// registration and failure release; no field guard spans these callbacks.
    #[inline(always)]
    pub unsafe fn on_attached_to_window_super<O: ViewObject + ?Sized>(&self, receiver: &O,
        read: &super::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        self.on_attached_to_window_super_shared(receiver.as_view_object(), read)
    }
    #[inline(never)]
    unsafe fn on_attached_to_window_super_shared(&self, receiver: &dyn ViewObject,
        read: &super::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        let transparent = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags & 0x200 != 0;
        if self.parent()?.is_some() && transparent {
            return Err(construction::unpaired("ViewParent.requestTransparentRegion"));
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3 &= !0x04;
        receiver.jump_drawables_to_current_state(Some(read))?;
        accessibility_node_id::initialize();
        // The unsafe superclass caller already keeps the actual derived
        // receiver/component through RETURN. This manager stores only Weak;
        // obtain that SAME physical allocation, not a new independent graph.
        let allocation = self.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let allocation: Arc<dyn ViewObject> = match allocation {
            Some(allocation) => allocation.upgrade()
                .ok_or_else(|| CallbackFailure::new(super::ReleasedViewAllocation))?,
            // Same legal base form as ViewReference::allocation. A missing
            // derived allocation never falls back to an unrelated base object.
            None if self.class_name == declaration_name!("android.view.View") =>
                self.self_reference.upgrade().ok_or_else(|| CallbackFailure::new(super::ReleasedViewAllocation))?,
            None => return Err(CallbackFailure::new(super::ReleasedViewAllocation)),
        };
        let id = receiver.get_accessibility_view_id();
        accessibility_node_id::register(&allocation, id);
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.accessibility_view_id = id;
            fields.accessibility_id_registered = true;
        }
        super::accessibility_events::reset_subtree_accessibility_state_changed(receiver)?;
        self.rebuild_outline()?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags & 2 != 0 {
            self.notify_focus_change_to_ime(true)?;
        }
        self.initialize_traversal_tracing(receiver)?;
        Ok(())
    }

    pub(super) unsafe fn jump_drawables_to_current_state_super(&self) -> Result<(), CallbackFailure> {
        for slot in 0..4 {
            if slot == 1 {
                let animator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .state_list_animator.clone();
                if let Some(animator) = animator {
                    let result = animator.jump_to_current_state();
                    result?;
                }
                continue;
            }
            let drawable = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                match slot { 0 => fields.background.clone(), 2 => fields.default_focus_highlight.clone(),
                    _ => fields.foreground_info.as_ref().and_then(|foreground| foreground.drawable.clone()) }
            };
            if let Some(drawable) = drawable {
                construction::with_drawable(&drawable, |drawable| drawable.jump_to_current_state())?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn rebuild_outline(&self) -> Result<(), CallbackFailure> {
        let Some(attach) = self.attach_info() else { return Ok(()); };
        let provider=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .outline_provider.clone();
        let Some(provider) = provider else {
            let node = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .render_node.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            return node
                .set_outline(None).map(|_| ());
        };
        let outline = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .tmp_outline.clone();
        outline.set_empty();
        outline.set_alpha(1.0);
        // Same shared AttachInfo temporary, not a per-call clone. Reentrant
        // provider/Drawable work may change it; the outer setter sees that change.
        // No View, AttachInfo or Outline storage loan spans either callback.
        let source=provider.source_root()?;
        let result=(||{
            provider.get_outline(&self.inherited_view(), &outline)?;
            let node = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .render_node.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            node.set_outline(Some(&outline)).map(|_| ())
        })();
        let _guard=(provider,source);
        result
    }

    pub(super) unsafe fn set_outline_provider_from_attribute(&self, value: i32)
        -> Result<(), CallbackFailure> {
        let provider = match value { 0 => Some(super::outline_provider::background()), 1 => None,
            2 => Some(super::outline_provider::bounds()),
            3 => Some(super::outline_provider::padded_bounds()), _ => return Ok(()) };
        self.set_outline_provider(provider)
    }

    /// Original isShown walks the same live parent chain up to ViewRootImpl.
    pub fn is_shown(&self) -> Result<bool, CallbackFailure> {
        if self.visibility() != 0 { return Ok(false); }
        let mut parent = self.parent()?;
        loop {
            let Some(current) = parent else { return Ok(false); };
            let Some(group) = current.inherited_group() else { return Ok(true); };
            if group.view().visibility() != 0 { return Ok(false); }
            parent = group.view().parent()?;
        }
    }

    pub(super) unsafe fn on_window_visibility_changed_super(&self, visibility: i32)
        -> Result<(), CallbackFailure> {
        if visibility == 0 { self.initial_awaken_scroll_bars()?; }
        Ok(())
    }

    /// Original View superclass body, invoked with the actual derived receiver.
    /// # Safety
    /// Same serialized hierarchy and whole component/Drawable callback roots.
    #[inline(always)]
    pub unsafe fn on_visibility_aggregated_super<O: ViewObject + ?Sized>(&self,
        receiver: &O, visible: bool) -> Result<(), CallbackFailure> {
        self.on_visibility_aggregated_super_shared(receiver.as_view_object(), visible)
    }
    #[inline(never)]
    unsafe fn on_visibility_aggregated_super_shared(&self,
        receiver: &dyn ViewObject, visible: bool) -> Result<(), CallbackFailure> {
        let old_visible = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let old = fields.private_flags3 & 0x2000_0000 != 0;
            if visible { fields.private_flags3 |= 0x2000_0000; }
            else { fields.private_flags3 &= !0x2000_0000; }
            old
        };
        if visible && self.attach_info().is_some() { self.initial_awaken_scroll_bars()?; }
        for slot in 0..3 {
            let drawable = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                match slot { 0 => fields.background.clone(), 1 => fields.default_focus_highlight.clone(),
                    _ => fields.foreground_info.as_ref().and_then(|foreground| foreground.drawable.clone()) }
            };
            if let Some(drawable) = drawable {
                if construction::with_drawable(&drawable, |drawable| Ok(drawable.is_visible()))? != visible {
                    construction::with_drawable(&drawable, |drawable| drawable.set_visible(visible, false))?;
                }
            }
        }
        if self.is_autofillable(receiver)? { self.notify_autofill_visibility_changed(receiver, visible)?; }
        if visible != old_visible {
            if self.is_accessibility_pane() {
                self.notify_accessibility_state_changed(if visible {0x10}else{0x20})?;
            }
            self.notify_content_capture_appearance(visible)?;
            let view = self.self_reference.upgrade().ok_or_else(|| CallbackFailure::new(super::ReleasedViewAllocation))?;
            if !view.system_gesture_exclusion_rects().is_empty() { view.post_gesture_update()?; }
            if !view.collect_prefer_keep_clear_rects()?.is_empty() { view.post_keep_clear_update()?; }
        }
        Ok(())
    }

    /// Original View gate and deferred-layout notification, not a session
    /// availability test. The actual caller retains this whole receiver/source
    /// through synchronous virtual work and failure's foreign release RETURN.
    #[inline(always)]
    pub(super) unsafe fn notify_autofill_enter_exit<O: ViewObject + ?Sized>(&self, receiver: &O, enter: bool)
        -> Result<(), CallbackFailure> {
        self.notify_autofill_enter_exit_shared(receiver.as_view_object(), enter)
    }
    #[inline(never)]
    unsafe fn notify_autofill_enter_exit_shared(&self, receiver: &dyn ViewObject, enter: bool)
        -> Result<(), CallbackFailure> {
        if !self.is_autofillable(receiver)? || self.attach_info().is_none() { return Ok(()); }
        let view = AutofillView { view: self, receiver };
        // Original getAutofillManager is evaluated AGAIN after the eligibility
        // and attached check. Both references retain their own original Context.
        let context = self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(notification) = context.autofill_manager()? else { return Ok(()); };
        if enter {
            if !self.is_laid_out() || !self.autofill_visible_to_user(receiver)? {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .private_flags3 |= 0x0800_0000;
            } else if self.autofill_visible_to_user(receiver)? {
                if receiver.is_focused()? { notification.notify_entered(&view)?; }
                else { notification.notify_fill_dialog(&view)?; }
            }
        } else if !receiver.is_focused()? { notification.notify_exited(&view)?; }
        Ok::<_, CallbackFailure>(())
    }

    fn is_autofillable(&self, receiver: &dyn ViewObject) -> Result<bool, CallbackFailure> {
        if receiver.get_autofill_type()? == 0 { return Ok(false); }
        let context = self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(manager) = context.autofill_manager()? else { return Ok(false); };
        if self.get_autofill_view_id()? <= i32::MAX / 2 { return Ok(false); }
        let view = AutofillView { view: self, receiver };
        let eligible = if (view.important_for_autofill()? && manager.trigger_on_filtered_important())
            || (!view.important_for_autofill()? && manager.trigger_on_unimportant()) {
            manager.is_autofillable(&view)?
        } else { view.important_for_autofill()? };
        if eligible { return Ok(true); }
        if !manager.augmented_autofill_enabled()? { return Ok(false); }
        manager.notify_augmented(&view)?;
        Ok(true)
    }

    fn notify_autofill_visibility_changed(&self, receiver: &dyn ViewObject, visible: bool)
        -> Result<(), CallbackFailure> {
        let context = self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(manager) = context.autofill_manager()? else { return Ok(()); };
        if self.get_autofill_view_id()? <= i32::MAX / 2 { return Ok(()); }
        let existing = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .autofill_visibility_handler.clone();
        if let Some(handler) = &existing { handler.remove_messages(0); }
        if visible { return manager.notify_visibility_changed(&AutofillView { view: self, receiver }, true); }

        let handler = match existing {
            Some(handler) => handler,
            None => {
                let queue = Looper::current_queue();
                let handler = Handler::new_on_queue(queue.as_ref())?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .autofill_visibility_handler = Some(handler.clone());
                handler
            }
        };
        let event = AutofillVisibility { view: self.inherited_view().reference()?, manager };
        match handler.typed(Arc::new(AutofillVisibilityDispatch)).send(event,
            MessageOptions { what: 0, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(failure) => Err(CallbackFailure::new(failure)),
        }
    }

    fn autofill_important(&self) -> Result<bool, CallbackFailure> {
        let mut parent = self.parent()?;
        while let Some(current) = parent {
            let Some(view) = current.field_view() else { break; };
            if matches!(view.important_for_autofill(), 4 | 8) { return Ok(false); }
            parent = view.parent()?;
        }
        match self.important_for_autofill() {
            1 | 4 => return Ok(true),
            2 | 8 => return Ok(false),
            0 => {},
            _ => return Ok(false),
        }
        let id = self.id();
        let generated = (id as u32) & 0xff00_0000 == 0 && (id as u32) & 0x00ff_ffff != 0;
        if id != -1 && !generated {
            let resources = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .resources.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let names = (|| {
                let entry = unsafe { crate::native_system_resources::reference_resource_entry_name(resources.borrowed_handle(), id as u32) }?;
                let package = unsafe { crate::native_system_resources::reference_resource_package_name(resources.borrowed_handle(), id as u32) }?;
                Ok::<_, native_resources_read_abi::ResourceReadError>((entry, package))
            })();
            match names {
                Ok((_entry, package)) => {
                    let actual = self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?.package_name()?;
                    if actual.as_ref().map_or(false, |actual| *actual == package) { return Ok(true); }
                },
                Err(error) if error.not_found => {},
                Err(error) => return Err(super::resource_failure(error)),
            }
        }
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).autofill_hints.is_some())
    }

    #[inline(always)]
    unsafe fn autofill_visible_to_user<O: ViewObject + ?Sized>(&self, receiver: &O)
        -> Result<bool, CallbackFailure> {
        self.is_visible_to_user(receiver.as_view_object())
    }
    /// Original View.isVisibleToUser for the whole View.
    /// # Safety
    /// `receiver` is the complete allocation for this View on its hierarchy owner.
    #[inline(never)]
    pub(crate) unsafe fn is_visible_to_user(&self, receiver: &dyn ViewObject)
        -> Result<bool, CallbackFailure> {
        let Some(attach) = self.attach_info() else { return Ok(false); };
        if attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window_visibility != 0 {
            return Ok(false);
        }
        drop(attach);
        let mut current = Some(receiver.inherited_view());
        while let Some(view) = current {
            if view.alpha() <= 0.0 { return Ok(false); }
            let transition = view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .transformation_info.as_ref().map_or(1.0, |info| info.transition_alpha);
            if transition <= 0.0 || view.visibility() != 0 { return Ok(false); }
            current = view.parent()?.and_then(|parent| parent.field_view());
        }
        self.attach_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut rect = crate::native_rect::Rect::default();
        self.global_visible_rect(Some(&mut rect), Some(&mut [0; 2]))
    }
    /// Original inherited getGlobalVisibleRect body. Each parent updates the
    /// caller's geometry, including partial mutations before an error.
    /// # Safety
    /// Call on the serialized hierarchy owner with the complete View and parent
    /// callback sources retained through the call and its final return.
    pub unsafe fn global_visible_rect(&self, rect: Option<&mut crate::native_rect::Rect>,
        mut offset: Option<&mut [i32; 2]>) -> Result<bool, CallbackFailure> {
        let bounds = self.bounds();
        let width = bounds[2].wrapping_sub(bounds[0]);
        let height = bounds[3].wrapping_sub(bounds[1]);
        if width <= 0 || height <= 0 { return Ok(false); }
        let rect = rect.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        *rect = crate::native_rect::Rect { left: 0, top: 0, right: width, bottom: height };
        if let Some(offset) = offset.as_deref_mut() {
            let scroll = self.scroll();
            *offset = [scroll[0].wrapping_neg(), scroll[1].wrapping_neg()];
        }
        match self.parent()? {
            Some(parent) => self.with_physical_receiver(|view| parent.child_visible_rect(view, rect, offset)),
            None => Ok(true),
        }
    }
    /// Original final getLocalVisibleRect offsets the caller's Rect only when
    /// the global visible query succeeds.
    /// # Safety
    /// Call on the serialized hierarchy owner with the complete View and parent
    /// callback sources retained through the call and its final return.
    pub unsafe fn local_visible_rect(&self, mut rect: Option<&mut crate::native_rect::Rect>)
        -> Result<bool, CallbackFailure> {
        let mut offset = [0; 2];
        if self.global_visible_rect(rect.as_deref_mut(), Some(&mut offset))? {
            rect.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .offset(offset[0].wrapping_neg(), offset[1].wrapping_neg());
            Ok(true)
        } else { Ok(false) }
    }

    pub(crate) fn notify_content_capture_appearance(&self, _appeared: bool) -> Result<(), CallbackFailure> {
        if let Some(attach) = self.attach_info() {
            if !attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .ready_for_content_capture_updates { return Ok(()); }
        }
        if self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .content_capture_options()?.is_none() { return Ok(()); }
        Err(construction::unpaired("View positive ContentCapture appearance/session"))
    }

    /// Original View.isImportantForContentCapture with ancestor exclusion,
    /// explicit modes, and the original child and Autofill hint heuristics.
    /// # Safety
    /// Same hierarchy owner and complete View/parent roots through diagnostics.
    pub unsafe fn is_important_for_content_capture(&self) -> Result<bool, CallbackFailure> {
        let flags=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags4;
        if flags&0x40!=0{return Ok(flags&0x80!=0);}
        let mut parent=self.parent()?;
        let mut excluded=false;
        while let Some(value)=parent{
            let Some(group)=value.inherited_group() else{break;};
            let importance=group.view().important_for_content_capture();
            if importance==8||importance==4{
                if crate::native_log_output::is_loggable("View.ContentCapture",2){
                    let mut text="View (".to_utf16_vec();
                    let receiver=self.reference()?;
                    text.extend(receiver.allocation()?.to_string_utf16()?);
                    text.extend(") is not important for content capture because parent ".encode_utf16());
                    let parent_receiver=group.view().reference()?;
                    text.extend(parent_receiver.allocation()?.to_string_utf16()?);
                    text.extend(format!("'s importance is {importance}").encode_utf16());
                    crate::native_log_output::verbose_nullable(crate::native_log_output::MAIN,
                        Some(&"View.ContentCapture".to_utf16_vec()),Some(&text))?;
                }
                excluded=true;break;
            }
            parent=group.view().parent()?;
        }
        let important=if excluded{false}else{
            let importance=self.important_for_content_capture();
            match importance{
                1|4=>true,
                2|8=>{
                    if crate::native_log_output::is_loggable("View.ContentCapture",2){
                        let mut text="View (".to_utf16_vec();
                        let receiver=self.reference()?;
                        text.extend(receiver.allocation()?.to_string_utf16()?);
                        text.extend(format!(") is not important for content capture because its importance is {importance}").encode_utf16());
                        crate::native_log_output::verbose_nullable(crate::native_log_output::MAIN,
                            Some(&"View.ContentCapture".to_utf16_vec()),Some(&text))?;
                    }false
                },
                0=>self.content_capture_auto_importance()?,
                _=>{
                    let mut text=format!("invalid content capture importance ({importance} on view ").to_utf16_vec();
                    let receiver=self.reference()?;
                    text.extend(receiver.allocation()?.to_string_utf16()?);
                    crate::native_log_output::warning_nullable(crate::native_log_output::MAIN,
                        Some(&"View.ContentCapture".to_utf16_vec()),Some(&text))?;
                    false
                },
            }
        };
        let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.private_flags4&=!0x80;
        if important{fields.private_flags4|=0x80;}
        fields.private_flags4|=0x40;
        Ok(important)
    }

    unsafe fn content_capture_auto_importance(&self) -> Result<bool, CallbackFailure> {
        let this = self.reference()?;
        if let Some(group) = this.allocation()?.inherited_group() {
            let mut index = 0;
            while index < group.child_count() {
                let important = group.with_child_at(index, |child| {
                    child.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .inherited_view().is_important_for_content_capture()
                })?;
                if important { return Ok(true); }
                index += 1;
            }
        }
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).autofill_hints.is_some())
    }

    /// Original protected same-field predicate, not inferred from layout or a
    /// nullable manager. Only a real appearance publisher may set this bit.
    pub fn notified_content_capture_appeared(&self)->bool{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags4&0x10!=0
    }

    pub(super) fn need_global_attributes_update(&self, force: bool) {
        let Some(attach) = self.attach_info() else { return; };
        if attach.recompute_global_attributes.load(Ordering::Relaxed) { return; }
        let fields = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if force || fields.keep_screen_on || attach.system_ui_visibility.load(Ordering::Relaxed) != 0
            || fields.has_system_ui_listeners {
            attach.recompute_global_attributes.store(true, Ordering::Relaxed);
        }
    }
}
