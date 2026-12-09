// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ViewParent methods on the actual Root. Root's constant resolved
//! direction answers are distinct from a ViewGroup's live View flags.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::ViewRootImpl;
use native_handler_runtime::CallbackFailure;
use crate::native_view::{View, ViewGroup, ViewReference};
use std::sync::Arc;

impl crate::native_view::ViewParent for ViewRootImpl {
    unsafe fn notify_subtree_accessibility_state_changed(
        &self, source: &ViewReference, change_type: i32,
    ) -> Result<(), CallbackFailure> {
        unsafe { self.post_window_content_changed(source, change_type) }
    }

    unsafe fn request_send_accessibility_event(
        &self, _: &ViewReference,
        event: &mut crate::native_accessibility_manager::event::AccessibilityEvent,
    ) -> Result<bool, CallbackFailure> {
        {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.view.is_none() || fields.stopped || fields.paused_for_transition { return Ok(false); }
        }
        if event.event_type != crate::native_accessibility_manager::event::WINDOW_CONTENT_CHANGED {
            unsafe { self.flush_pending_window_content_changed()?; }
        }
        let manager = self.accessibility.get().expect("original AccessibilityManager assigned");
        unsafe { crate::native_accessibility_manager::send_accessibility_event(manager.borrowed_instance_handle(), event)?; }
        Ok(true)
    }
    unsafe fn focus_search(&self, focused: &ViewReference, direction: i32) -> Result<Option<ViewReference>, CallbackFailure> {
        self.check_thread()?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.is_none() { return Ok(None); }
        match self.live_view()?.allocation()?.inherited_group() {
            Some(group) => group.find_next_focus(Some(focused), None, direction),
            None => Ok(None),
        }
    }

    /// Original Root requestChildRectangleOnScreen: scrollToRectOrFocus only pans when the
    /// visible insets exceed the content insets. The accessibility rectangle report has no
    /// Native window-magnification consumer yet and is not sent.
    unsafe fn request_child_rectangle_on_screen(&self, child: &ViewReference, rect: &mut [i32; 4],
        immediate: bool) -> Result<bool, CallbackFailure> {
        child.view().offset_content_rect_into_parent(rect);
        let [left, top, right, bottom] = *rect;
        let rect = crate::native_rect::Rect { left, top, right, bottom };
        unsafe { self.scroll_to_rect_or_focus(Some(rect), immediate) }
    }
    unsafe fn request_disallow_intercept_touch_event(&self,_disallow:bool)->Result<(),CallbackFailure>{Ok(())}
    unsafe fn on_stop_nested_scroll(&self,_child:&ViewReference)->Result<(),CallbackFailure>{Ok(())}
    unsafe fn request_child_focus(&self,_child:&ViewReference,_focused:Option<&ViewReference>)->Result<(),CallbackFailure>{
        self.check_thread()?;self.schedule_traversals()
    }
    unsafe fn clear_child_focus(&self,_child:&ViewReference)->Result<(),CallbackFailure>{
        self.check_thread()?;self.schedule_traversals()
    }
    unsafe fn focusable_view_available(&self,view:&ViewReference)->Result<(),CallbackFailure>{
        self.check_thread()?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.is_some(){
            if !self.live_view()?.allocation()?.has_focus(){
                if super::ALWAYS_ASSIGN_FOCUS.load(std::sync::atomic::Ordering::Relaxed) || !self.attach_info.get().expect("original AttachInfo assigned").fields.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).in_touch_mode {
                    view.allocation()?.request_focus(130,None)?;
                }
            }else if let Some(focused)=self.live_view()?.find_focus()?{
                if let Some(group)=focused.allocation()?.inherited_group(){
                    if group.descendant_focusability()==0x40000 && Self::is_view_descendant_of(view.view(),Arc::as_ptr(focused.view()) as usize)?{
                        view.allocation()?.request_focus(130,None)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn window_insets_controller_reference(&self)->Result<Option<native_application_abi::Reference>,CallbackFailure>{
        crate::native_view_root_impl::ConfigurationRoot::window_insets_controller_reference(self).map(Some)
    }
    fn source_allocation_identity(&self) -> usize { self as *const Self as usize }
    fn source_root_independent(&self)
        -> Result<native_application_abi::SourceLease, CallbackFailure> {
        // Same Root already owns its actual Context and whole component/code.
        // Original assignParent(null) retires this relation during removal.
        self.rooted().source_reference()
    }
    fn invalidate_child_nullable(&self, _child: &View,
        dirty: Option<&Arc<std::sync::Mutex<crate::native_rect::Rect>>>) -> Result<(), CallbackFailure> {
        crate::native_view::ViewParent::invalidate_child_in_parent(self, None, dirty).map(|_| ())
    }
    fn on_descendant_invalidated(&self, _child: &View, descendant: &View)
        -> Result<(), CallbackFailure> {
        // Original TODO deliberately does not call checkThread here.
        if descendant.draw_animation_flag() {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_animating = true;
        }
        unsafe { self.invalidate_root() }
    }
    fn invalidate_child(&self, _child: &View,
        dirty: &Arc<std::sync::Mutex<crate::native_rect::Rect>>) -> Result<(), CallbackFailure> {
        crate::native_view::ViewParent::invalidate_child_in_parent(self, None, Some(dirty)).map(|_| ())
    }
    fn mark_root_is_animating(&self) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_animating = true;
    }
    fn invalidate_child_in_parent(&self, _location: Option<&Arc<std::sync::Mutex<[i32; 2]>>>,
        dirty: Option<&Arc<std::sync::Mutex<crate::native_rect::Rect>>>)
        -> Result<Option<Arc<dyn crate::native_view::ViewParent>>, CallbackFailure> {
        unsafe { self.check_thread()?; }
        let Some(dirty) = dirty else {
            unsafe { self.invalidate_root()?; }
            return Ok(None);
        };
        if dirty.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
            && !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_animating {
            return Ok(None);
        }
        let (scroll, translator) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.cur_scroll_y, fields.translator.clone())
        };
        let mut damage = *dirty.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if scroll != 0 || translator.is_some() {
            if scroll != 0 { damage.offset(0, scroll.wrapping_neg()); }
            if let Some(translator) = translator { damage.scale(translator.application_scale()); }
            if self.attach_info.get().expect("original AttachInfo assigned").fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).scaling_required {
                damage.inset([-1; 4]);
            }
        }
        let scale = self.attach_info.get().expect("original AttachInfo assigned").fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).application_scale;
        let schedule = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut dirty = fields.dirty.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            dirty.union(damage);
            let window = crate::native_rect::Rect { left: 0, top: 0,
                right: (fields.width as f32 * scale + 0.5) as i32,
                bottom: (fields.height as f32 * scale + 0.5) as i32 };
            let intersected = dirty.intersect(window);
            if !intersected { *dirty = crate::native_rect::Rect::default(); }
            !fields.will_draw_soon && (intersected || fields.is_animating)
        };
        if schedule { unsafe { self.schedule_traversals()?; } }
        Ok(None)
    }
    fn on_descendant_unbuffered_requested(&self) -> Result<(), CallbackFailure> {
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = view.inherited_view().unbuffered_input_source();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .unbuffered_input_source = source;
        Ok(())
    }
    fn can_resolve_layout_direction(&self) -> Result<bool, CallbackFailure> { Ok(true) }
    fn is_layout_direction_resolved(&self) -> bool { true }
    fn layout_direction(&self) -> Result<i32, CallbackFailure> { Ok(0) }
    fn can_resolve_text_direction(&self) -> Result<bool, CallbackFailure> { Ok(true) }
    fn is_text_direction_resolved(&self) -> bool { true }
    fn text_direction(&self) -> i32 { 1 }
    fn can_resolve_text_alignment(&self) -> Result<bool, CallbackFailure> { Ok(true) }
    fn is_text_alignment_resolved(&self) -> bool { true }
    fn text_alignment(&self) -> i32 { 1 }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> { None }
    fn root_scroll_y(&self) -> Option<i32> {
        Some(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cur_scroll_y)
    }
    unsafe fn child_visible_rect(&self, child: &View,
        rect: &mut crate::native_rect::Rect, _offset: Option<&mut [i32; 2]>)
        -> Result<bool, CallbackFailure> {
        let (view, width, height) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.view.clone(), fields.width, fields.height)
        };
        if !view.as_ref().map_or(false, |view| std::ptr::eq(view.inherited_view().as_ref(), child)) {
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &"child is not mine, honest!".to_utf16_vec())));
        }
        Ok(rect.intersect(crate::native_rect::Rect { left: 0, top: 0, right: width, bottom: height }))
    }
    fn recompute_view_attributes(&self, child: &View) -> Result<(), CallbackFailure> {
        // This original preflight reads only shared Thread identity/Throwable
        // fields; it precedes every Root main-owner scheduling operation.
        unsafe { self.check_thread()?; }
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view.clone();
        if view.as_ref().map_or(false, |view| std::ptr::eq(view.inherited_view().as_ref(), child)) {
            self.attach_info.get().expect("original AttachInfo assigned")
                .recompute_global_attributes.store(true, std::sync::atomic::Ordering::Relaxed);
            if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).will_draw_soon {
                // checkThread above establishes the original Root/main caller;
                // this same allocation retains its complete Context/code root.
                unsafe { self.schedule_traversals()?; }
            }
        }
        Ok(())
    }
    fn is_layout_requested(&self) -> Result<bool, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).layout_requested)
    }
    fn request_layout(&self) -> Result<(), CallbackFailure> {
        // Original requestLayout itself checks before any main-owner work.
        unsafe { ViewRootImpl::request_layout(self) }
    }
    fn request_fit_system_windows(&self) -> Result<(), CallbackFailure> {
        // Original requestFitSystemWindows has that same preceding thread check.
        unsafe { ViewRootImpl::request_fit_system_windows(self) }
    }
    fn child_has_transient_state_changed(&self, _child: &View, _state: bool)
        -> Result<(), CallbackFailure> {
        // Original ViewRootImpl has an actual empty body; Group propagation is separate.
        Ok(())
    }
    fn child_drawable_state_changed(&self, _child: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        // Original ViewRootImpl.childDrawableStateChanged is empty.
        Ok(())
    }
}
