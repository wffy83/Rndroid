// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View recording and its concrete virtual draw entry points. A failed
//! draw still follows the original endRecording/setDisplayListProperties finally;
//! unpaired positive drawing operations never become an empty display list.
use super::*;
use crate::native_render_node::RenderNode;

impl ViewReadLoan<'_> {
    /// Records the same View under the renderer's live hierarchy borrow.
    /// # Safety
    /// The loan and recording belong to the hierarchy's owner thread.
    pub(crate) unsafe fn update_display_list(&self) -> Result<RenderNode, CallbackFailure> {
        let receiver = self.receiver.allocation()?;
        unsafe { self.view().update_display_list_if_dirty(receiver.as_ref(), self) }
    }
}

impl View {
    /// Original Root drawSoftware PFLAG_DRAWN prefix on this same View.
    pub fn mark_drawn(&self) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags |= 0x20;
    }
    /// Original attached drawing-time query; detached Views return zero.
    pub fn drawing_time(&self) -> i64 {
        self.attach_info().map_or(0, |info| info.fields.lock().unwrap_or_else(|e| e.into_inner()).drawing_time)
    }
    /// Original ThreadedRenderer.updateViewTreeDisplayList flag prefix.
    pub fn prepare_tree_display_list(&self) {
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.private_flags |= 0x20;
        fields.recreate_display_list = fields.private_flags & i32::MIN != 0;
        fields.private_flags &= !i32::MIN;
    }
    /// Original child recreate prefix differs from the renderer's DRAWN prefix.
    pub(super) fn prepare_child_display_list(&self) {
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.recreate_display_list = fields.private_flags & i32::MIN != 0;
        fields.private_flags &= !i32::MIN;
    }
    /// Original normal-only post-update assignment, not a finally rollback.
    pub fn finish_tree_display_list(&self) {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).recreate_display_list = false;
    }
    fn mark_recorded(&self) {
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.private_flags = (fields.private_flags | 0x20 | 0x8000) & !0x0020_0000;
    }
    #[inline(never)]
    unsafe fn update_display_list_if_dirty(&self, receiver: &dyn ViewObject, read: &ViewReadLoan<'_>)
        -> Result<RenderNode, CallbackFailure> {
        let node = self.fields.lock().unwrap_or_else(|e| e.into_inner()).render_node.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let can_record = self.attach_info().map_or(false, |info|
            info.fields.lock().unwrap_or_else(|e| e.into_inner()).threaded_renderer.is_some());
        if !can_record { return Ok(node); }
        let (cache_valid, recreate) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.private_flags & 0x8000 != 0, fields.recreate_display_list)
        };
        // Preserve Java's short-circuit validity reads, including the second
        // independent nIsValid call on the entered branch.
        if !cache_valid || !node.has_display_list() || recreate {
            if node.has_display_list() && !self.fields.lock().unwrap_or_else(|e| e.into_inner()).recreate_display_list {
                self.mark_recorded();
                if let Some(group) = receiver.inherited_group() {
                    group.dispatch_get_display_list_for_children(read)?;
                }
                return Ok(node);
            }
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).recreate_display_list = true;
            let bounds = self.fields.lock().unwrap_or_else(|e| e.into_inner()).bounds;
            let width = bounds[2].wrapping_sub(bounds[0]);
            let height = bounds[3].wrapping_sub(bounds[1]);
            let layer_type = self.fields.lock().unwrap_or_else(|e| e.into_inner()).layer_type;
            node.clear_stretch();
            let recording = node.begin_recording(width, height)?;
            let canvas = DrawingCanvas::Recording(&recording);
            let body = (|| {
                if layer_type == 1 {
                    self.build_drawing_cache(receiver, read, true)?;
                    if let Some(bitmap) = self.get_drawing_cache(receiver, read, true)? {
                        let paint = self.fields.lock().unwrap_or_else(|e| e.into_inner()).layer_paint.clone();
                        if let Some(paint) = paint {
                            paint.draw_bitmap(&canvas, &bitmap, 1.0)?;
                        } else {
                            canvas.draw_bitmap_with_owner_paint(Some(&bitmap), 0.0, 0.0, std::ptr::null())?;
                        }
                    }
                    return Ok(());
                }
                receiver.compute_scroll()?;
                let scroll = self.fields.lock().unwrap_or_else(|e| e.into_inner()).scroll;
                canvas.translate(scroll[0].wrapping_neg() as f32, scroll[1].wrapping_neg() as f32);
                self.mark_recorded();
                if self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags & 0x80 != 0 {
                    receiver.dispatch_draw_in_read(&canvas, read)?;
                    self.draw_autofilled_highlight(&canvas)?;
                    unsafe { self.draw_overlay(&canvas)? };
                    self.debug_draw_focus_if_needed(&canvas)?;
                } else { receiver.draw_in_read(&canvas, read)?; }
                Ok(())
            })();
            // Original finally is sequential: an end failure skips properties;
            // either finally failure supersedes an earlier draw failure.
            node.end_recording()?;
            self.set_display_list_properties(receiver, &node)?;
            body?;
        } else { self.mark_recorded(); }
        Ok(node)
    }
    #[inline(always)]
    unsafe fn set_display_list_properties<T: ViewObject + ?Sized>(&self, receiver: &T, node: &RenderNode)
        -> Result<(), CallbackFailure> {
        self.set_display_list_properties_shared(receiver.as_view_object(), node)
    }
    #[inline(never)]
    unsafe fn set_display_list_properties_shared(&self, receiver: &dyn ViewObject, node: &RenderNode)
        -> Result<(), CallbackFailure> {
        let flags = self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags3;
        let overlapping = if flags & 0x0100_0000 != 0 { flags & 0x0080_0000 != 0 }
            else { receiver.has_overlapping_rendering()? };
        node.set_has_overlapping_rendering(overlapping);
        let parent = self.parent()?.and_then(|parent| parent.inherited_group());
        node.set_clip_to_bounds(parent.as_ref().map_or(false, |parent| parent.boolean_flag(1)));
        if parent.as_ref().map_or(false, |parent| parent.boolean_flag(0x800)) {
            return Err(construction::unpaired("ViewGroup getChildStaticTransformation display-list properties"));
        }
        let alpha = self.fields.lock().unwrap_or_else(|e| e.into_inner()).transformation_info.as_ref()
            .map(|info| info.alpha * info.transition_alpha);
        if let Some(mut alpha) = alpha {
            if alpha < 1.0 && receiver.on_set_alpha((255.0 * alpha) as i32)? { alpha = 1.0; }
            node.set_alpha(alpha);
        }
        Ok(())
    }
    /// Original View.draw superclass body, with actual onDraw/Group dispatch.
    /// # Safety
    /// Same original main View/component and active recording Canvas leases.
    #[inline(always)]
    pub unsafe fn draw_super<T: ViewObject + ?Sized>(&self, receiver: &T, canvas: &DrawingCanvas<'_>, read: &ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        self.draw_super_shared(receiver.as_view_object(), canvas, read)
    }
    #[inline(never)]
    unsafe fn draw_super_shared(&self, receiver: &dyn ViewObject, canvas: &DrawingCanvas<'_>, read: &ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.private_flags = (fields.private_flags & !0x0020_0000) | 0x20;
        }
        self.draw_background(canvas)?;
        let edges = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view_flags
            & super::scrollbars::FADING_EDGE_MASK;
        if edges == 0 {
            receiver.on_draw_in_read(canvas, read)?;
            receiver.dispatch_draw_in_read(canvas, read)?;
        } else {
            self.draw_content_with_fading_edges(receiver, canvas, read, edges)?;
        }
        self.draw_autofilled_highlight(canvas)?;
        unsafe { self.draw_overlay(canvas)? };
        self.draw_foreground(receiver, canvas)?;
        self.draw_default_focus_highlight(canvas)?;
        self.debug_draw_focus_if_needed(canvas)
    }

    unsafe fn draw_default_focus_highlight(&self, canvas: &DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        let (highlight, bounds) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(highlight) = fields.default_focus_highlight.clone().filter(|_| fields.private_flags & 2 != 0)
            else { return Ok(()); };
            let bounds = if std::mem::take(&mut fields.default_focus_highlight_size_changed) {
                let [x, y] = fields.scroll;
                let [left, top, right, bottom] = fields.bounds;
                Some(crate::native_rect::Rect {
                    left: x, top: y,
                    right: x.wrapping_add(right.wrapping_sub(left)),
                    bottom: y.wrapping_add(bottom.wrapping_sub(top)),
                })
            } else { None };
            (highlight, bounds)
        };
        if let Some(bounds) = bounds {
            construction::with_drawable(&highlight, |drawable| drawable.set_bounds(bounds))?;
        }
        // setBounds can call back into this View. Read the current drawable again.
        let highlight = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .default_focus_highlight.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        construction::with_drawable(&highlight, |drawable| drawable.draw(canvas))
    }
    unsafe fn draw_background(&self, canvas: &DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        let background = self.background();
        let Some(background) = background else { return Ok(()) };
        // Original bounds helper re-reads the live mBackground, not the earlier
        // drawBackground local. No View/Drawable guard crosses callback/outline.
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).background_size_changed {
            if let Some(live) = self.background() {
                let bounds = self.fields.lock().unwrap_or_else(|e| e.into_inner()).bounds;
                construction::with_drawable(&live, |drawable| drawable.set_bounds(crate::native_rect::Rect {
                    left: 0, top: 0, right: bounds[2].wrapping_sub(bounds[0]),
                    bottom: bounds[3].wrapping_sub(bounds[1]) }))?;
                self.fields.lock().unwrap_or_else(|e| e.into_inner()).background_size_changed = false;
                self.rebuild_outline()?;
            }
        }
        let hardware = self.attach_info().map_or(false, |info|
            info.fields.lock().unwrap_or_else(|e| e.into_inner()).threaded_renderer.is_some());
        if canvas.is_hardware_accelerated() && hardware {
            let existing = self.fields.lock().unwrap_or_else(|e| e.into_inner()).background_render_node.clone();
            let node = match existing {
                Some(node) => node,
                None => {
                    let name = construction::with_drawable(&background, |drawable| drawable.class_name_utf16())?;
                    let allocation = self.original_allocation_for_rtl()?;
                    let bridge = Arc::new(ViewAnimationHostBridge { view: Arc::downgrade(&allocation.inherited_view()) });
                    let node = RenderNode::create(Some(&name), Some(crate::native_render_node::AnimationHostReference::new(bridge)))?;
                    node.set_background_usage();
                    node
                }
            };
            let bounds = construction::with_drawable(&background, |drawable| drawable.bounds())?;
            node.clear_stretch();
            let recording = node.begin_recording(bounds.width(), bounds.height())?;
            recording.translate(bounds.left.wrapping_neg() as f32, bounds.top.wrapping_neg() as f32);
            // getDrawableRenderNode records into a temporary canvas. After
            // endRecording, submit that node to the caller's canvas below.
            let body = {
                let background_canvas = DrawingCanvas::Recording(&recording);
                construction::with_drawable(&background, |drawable| drawable.draw(&background_canvas))
            };
            node.end_recording()?;
            body?;
            node.set_bounds(bounds.left, bounds.top, bounds.right, bounds.bottom);
            node.set_project_backwards(construction::with_drawable(&background, |drawable| drawable.is_projected())?);
            node.set_projection_receiver(true);
            node.set_clip_to_bounds(false);
            let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).background_render_node.replace(node.clone());
            drop(retired);
            if node.has_display_list() {
                node.set_translation_x(self.fields.lock().unwrap_or_else(|e| e.into_inner()).scroll[0] as f32);
                node.set_translation_y(self.fields.lock().unwrap_or_else(|e| e.into_inner()).scroll[1] as f32);
                canvas.draw_render_node(Some(&node))?;
                return Ok(());
            }
        }
        let scroll = self.fields.lock().unwrap_or_else(|e| e.into_inner()).scroll;
        if scroll[0] | scroll[1] == 0 {
            construction::with_drawable(&background, |drawable| drawable.draw(canvas))?;
        } else {
            canvas.translate(scroll[0] as f32, scroll[1] as f32);
            construction::with_drawable(&background, |drawable| drawable.draw(canvas))?;
            canvas.translate(scroll[0].wrapping_neg() as f32, scroll[1].wrapping_neg() as f32);
        }
        Ok(())
    }
    #[inline(always)]
    unsafe fn draw_foreground<T: ViewObject + ?Sized>(&self, receiver: &T, canvas: &DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        self.draw_foreground_shared(receiver.as_view_object(), canvas)
    }
    #[inline(never)]
    unsafe fn draw_foreground_shared(&self, receiver: &dyn ViewObject, canvas: &DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        self.draw_scroll_indicators(receiver, canvas)?;
        self.draw_scroll_bars(receiver, canvas)?;
        let (foreground, container) = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            let [left, top, right, bottom] = fields.bounds;
            let [padding_left, padding_top, padding_right, padding_bottom] = fields.padding;
            let Some(info) = fields.foreground_info.as_mut() else { return Ok(()); };
            let Some(foreground) = info.drawable.clone() else { return Ok(()); };
            let container = std::mem::take(&mut info.bounds_changed).then(|| {
                let width = right.wrapping_sub(left);
                let height = bottom.wrapping_sub(top);
                if info.inside_padding {
                    [0, 0, width, height]
                } else {
                    [padding_left, padding_top, width.wrapping_sub(padding_right),
                        height.wrapping_sub(padding_bottom)]
                }
            });
            (foreground, container)
        };
        if let Some(container) = container {
            let rtl = self.layout_direction()? == 1;
            let gravity = self.foreground_gravity();
            unsafe {
                construction::with_drawable(&foreground, |drawable| {
                    let width = drawable.intrinsic_width()?;
                    let height = drawable.intrinsic_height()?;
                    let [left, top, right, bottom] = crate::native_view_gravity::apply(
                        gravity, width, height, container, rtl,
                    );
                    drawable.set_bounds(crate::native_rect::Rect { left, top, right, bottom })
                })?;
            }
        }
        // The original foreground local is also the receiver of draw after setBounds.
        unsafe { construction::with_drawable(&foreground, |drawable| drawable.draw(canvas)) }
    }
    pub(super) unsafe fn draw_autofilled_highlight(&self, _canvas: &DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        let show = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.private_flags3 & 0x1_0000 != 0 && fields.private_flags4 & 0x200 == 0
        };
        if show {
            return Err(construction::unpaired("View autofilled Drawable highlight query/draw"));
        }
        Ok(())
    }
    unsafe fn debug_draw_focus_if_needed(&self, _canvas: &DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        if self.attach_info().map_or(false, |info| info.fields.lock().unwrap_or_else(|e| e.into_inner()).debug_layout)
            && self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags & 2 != 0 {
            return Err(construction::unpaired("View debug focus Canvas primitives"));
        }
        Ok(())
    }
}

impl ViewGroup {
    pub(super) unsafe fn dispatch_get_display_list_for_children(&self, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let (children, count) = self.rooted_child_array_in_read(Some(read.receiver))?;
        for index in 0..count {
            children.with_child_in_read(index, |child, source| {
            let source = source.ok_or_else(|| construction::unpaired("display-list child has no actual selected read"))?;
            let read = ViewReadLoan::new(source);
            let view = child.inherited_view();
            if view.visibility() == 0 || view.fields.lock().unwrap_or_else(|e| e.into_inner()).current_animation.is_some() {
                view.prepare_child_display_list();
                view.update_display_list_if_dirty(child.as_ref(), &read)?;
                view.finish_tree_display_list();
            }
            Ok(())
            })?;
        }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).transient_indices.is_some() {
            return Err(construction::unpaired("ViewGroup transient display-list recreation"));
        }
        if let Some(overlay) = self.view.existing_overlay() {
            unsafe { overlay.update_children_display_lists()? };
        }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).disappearing_children.as_ref()
            .map_or(false, |children| !children.is_empty()) {
            return Err(construction::unpaired("ViewGroup actual live disappearing display-list loop"));
        }
        Ok(())
    }
    /// Draw this same Group's original child sequence on the active Canvas.
    /// # Safety
    /// `read` names this exact inherited View and retains its selected fields
    /// and outer guard on the original serialized View/Canvas owner. Keep that
    /// guard, the active Canvas and callback code through child virtual calls,
    /// failure and original release RETURN. Child loans stay synchronous;
    /// escaping API/queued objects require their own actual acceptance.
    pub unsafe fn dispatch_draw_super(&self, canvas: &DrawingCanvas<'_>, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        unsafe { self.dispatch_draw_children(canvas, read, true, None) }
    }

    /// AbsListView clips both the selector and the children to the padding
    /// before calling ViewGroup.dispatchDraw.
    pub(crate) unsafe fn dispatch_draw_children(
        &self,
        canvas: &DrawingCanvas<'_>,
        read: &ViewReadLoan<'_>,
        apply_padding_clip: bool,
        list: Option<&crate::native_adapter::list_view::ListView>,
    ) -> Result<(), CallbackFailure> {
        let (children, count) = self.rooted_child_array_in_read(Some(read.receiver))?;
        let flags = self.fields.lock().unwrap_or_else(|e| e.into_inner()).flags;
        if flags & 8 != 0 && self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout_animation_controller.is_some() {
            return Err(construction::unpaired("ViewGroup actual layout-animation bind/start"));
        }
        let clip_to_padding = apply_padding_clip && flags & 0x22 == 0x22;
        let mut clip_save_count = 0;
        if clip_to_padding {
            clip_save_count = canvas.save_clip();
            let fields = self.view.fields.lock().unwrap_or_else(|e| e.into_inner());
            let (scroll, padding, bounds) = (fields.scroll, fields.padding, fields.bounds);
            drop(fields);
            let _not_empty = canvas.clip_rect(scroll[0].wrapping_add(padding[0]) as f32,
                scroll[1].wrapping_add(padding[1]) as f32,
                scroll[0].wrapping_add(bounds[2].wrapping_sub(bounds[0])).wrapping_sub(padding[2]) as f32,
                scroll[1].wrapping_add(bounds[3].wrapping_sub(bounds[1])).wrapping_sub(padding[3]) as f32);
        }
        self.view.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags &= !0x40;
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).flags &= !4;
        let drawing_time = self.view.drawing_time();
        canvas.enable_z(true);
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).transient_indices.as_ref().map_or(false, |indices| !indices.is_empty()) {
            return Err(construction::unpaired("ViewGroup actual transient Canvas child loop"));
        }
        let draws_with_node = self.view.attach_info().map_or(false, |info|
            info.fields.lock().unwrap_or_else(|e| e.into_inner()).hardware_accelerated)
            && canvas.is_hardware_accelerated();
        let ordered = if draws_with_node { None } else { self.build_ordered_child_list(read)? };
        let custom_order = ordered.is_none()&&self.boolean_flag(0x400);
        for index in 0..count {
            let child_index=self.get_and_verify_preordered_index(count,index,custom_order)?;
            let draw = |child: &Arc<dyn ViewObject>, source: &super::ViewReadSource| {
                let read = ViewReadLoan::new(source);
                let view = child.inherited_view();
                if view.visibility() == 0 || view.fields.lock().unwrap_or_else(|e| e.into_inner()).current_animation.is_some() {
                    // Same package-private View.draw(Canvas, parent, time).
                    view.draw_as_child(child.as_ref(), canvas, self, drawing_time, &read)?;
                    if let Some(list) = list {
                        if view.drawing_cache_failed() { list.child_drawing_cache_failed(); }
                    }
                }
                Ok(())
            };
            match &ordered {
                Some(ordered) => ordered.with_child_in_read(child_index, draw)?,
                None => children.with_child_in_read(child_index, |child, source| draw(child,
                    source.ok_or_else(|| construction::unpaired("draw child has no actual selected read"))?))?,
            }
        }
        if let Some(ordered) = ordered {
            // Original normal-return clear. The last traversal lease also
            // retires private temporary entries after an exceptional exit.
            ordered.clear();
        }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).disappearing_children.as_ref()
            .map_or(false, |children| !children.is_empty()) {
            return Err(construction::unpaired("ViewGroup actual live reverse disappearing Canvas loop"));
        }
        canvas.enable_z(false);
        if self.view.attach_info().map_or(false, |info| info.fields.lock().unwrap_or_else(|e| e.into_inner()).debug_layout) {
            return Err(construction::unpaired("ViewGroup onDebugDraw bounds/margins"));
        }
        if clip_to_padding { canvas.restore_to_count(clip_save_count)?; }
        let flags = self.fields.lock().unwrap_or_else(|e| e.into_inner()).flags;
        if flags & 4 != 0 { self.view.invalidate_detached(true, true)?; }
        if flags & 0x10 == 0 && flags & 0x200 == 0 {
            let controller = self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout_animation_controller.clone();
            let _controller = controller.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            return Err(construction::unpaired("ViewGroup actual layout-animation isDone/post end"));
        }
        Ok(())
    }
}

impl View {
    #[inline(always)]
    unsafe fn draw_as_child<T: ViewObject + ?Sized>(&self, receiver: &T, canvas: &DrawingCanvas<'_>,
        parent: &ViewGroup, _drawing_time: i64, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.draw_as_child_shared(receiver.as_view_object(), canvas, parent, _drawing_time, read)
    }
    #[inline(never)]
    unsafe fn draw_as_child_shared(&self, receiver: &dyn ViewObject, canvas: &DrawingCanvas<'_>,
        parent: &ViewGroup, _drawing_time: i64, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let mut with_node = self.attach_info().map_or(false, |info|
            info.fields.lock().unwrap_or_else(|e| e.into_inner()).hardware_accelerated)
            && canvas.is_hardware_accelerated();
        let node = self.fields.lock().unwrap_or_else(|e| e.into_inner()).render_node.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let child_identity = node.has_identity_matrix();
        let parent_flags = parent.fields.lock().unwrap_or_else(|e| e.into_inner()).flags;
        if parent_flags & 0x100 != 0 {
            parent.clear_child_transformation();
            parent.fields.lock().unwrap_or_else(|e| e.into_inner()).flags &= !0x100;
        }
        let scaling = self.attach_info().map_or(false, |info|
            info.fields.lock().unwrap_or_else(|e| e.into_inner()).scaling_required);
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).current_animation.is_some() {
            return Err(construction::unpaired("View actual legacy child animation"));
        }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags3 & 1 != 0 {
            node.clear_animation_matrix();
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags3 &= !1;
        }
        if !with_node && parent_flags & 0x800 != 0 {
            return Err(construction::unpaired("ViewGroup actual child static Transformation"));
        }
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags |= 0x20;
        let bounds = self.fields.lock().unwrap_or_else(|e| e.into_inner()).bounds;
        if child_identity && parent_flags & (0x800 | 1) == 1
            && canvas.quick_reject(bounds[0] as f32, bounds[1] as f32, bounds[2] as f32, bounds[3] as f32)
            && self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags & 0x40 == 0 {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags2 |= 0x1000_0000;
            return Ok(());
        }
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags2 &= !0x1000_0000;
        if canvas.is_hardware_accelerated() { self.prepare_child_display_list(); }
        let mut layer_type = self.layer_type();
        let cache = if layer_type == 1 || !with_node {
            if layer_type != 0 {
                layer_type = 1;
                self.build_drawing_cache(receiver, read, true)?;
            }
            self.get_drawing_cache(receiver, read, true)?
        } else { None };
        let node = if with_node {
            let node = self.update_display_list_if_dirty(receiver, read)?;
            if !node.has_display_list() { with_node = false; }
            node
        } else { node };
        let mut scroll = [0; 2];
        if !with_node {
            receiver.compute_scroll()?;
            scroll = self.fields.lock().unwrap_or_else(|e| e.into_inner()).scroll;
        }
        let drawing_with_cache = !with_node && cache.is_some();
        let offset_for_scroll = !with_node && cache.is_none();
        let mut restore_to = -1;
        if !with_node {
            restore_to = canvas.save();
            let origin = if offset_for_scroll { scroll } else { [0, 0] };
            canvas.translate(bounds[0].wrapping_sub(origin[0]) as f32, bounds[1].wrapping_sub(origin[1]) as f32);
        }
        if !offset_for_scroll && scaling {
            if with_node { restore_to = canvas.save(); }
            let info = self.attach_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let scale = 1.0 / info.fields.lock().unwrap_or_else(|e| e.into_inner()).application_scale;
            canvas.scale(scale, scale);
        }
        let alpha = if with_node { 1.0 } else {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).transformation_info.as_ref()
                .map_or(1.0, |info| info.alpha * info.transition_alpha)
        };
        let identity = node.has_identity_matrix();
        if alpha < 1.0 || !identity || self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags3 & 2 != 0 {
            if !child_identity && !with_node {
                let origin = if offset_for_scroll { scroll } else { [0, 0] };
                canvas.translate(origin[0] as f32, origin[1] as f32);
                let matrix = self.get_matrix()?;
                let mut matrix = matrix.lock().unwrap_or_else(|e| e.into_inner());
                canvas.concat(Some(&mut matrix))?;
                drop(matrix);
                canvas.translate(origin[0].wrapping_neg() as f32, origin[1].wrapping_neg() as f32);
            }
            if alpha < 1.0 || self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags3 & 2 != 0 {
                {
                    let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                    if alpha < 1.0 { fields.private_flags3 |= 2; } else { fields.private_flags3 &= !2; }
                }
                parent.fields.lock().unwrap_or_else(|e| e.into_inner()).flags |= 0x100;
                if !drawing_with_cache && !receiver.on_set_alpha((255.0 * alpha) as i32)? {
                    if with_node {
                        let final_alpha = self.fields.lock().unwrap_or_else(|e| e.into_inner()).transformation_info.as_ref()
                            .map_or(1.0, |info| info.alpha * info.transition_alpha);
                        node.set_alpha(alpha * final_alpha);
                    } else if layer_type == 0 {
                        canvas.save_layer_alpha(Some([scroll[0] as f32, scroll[1] as f32,
                            scroll[0].wrapping_add(self.width()) as f32,
                            scroll[1].wrapping_add(self.height()) as f32]),
                            (255.0 * alpha) as i32, 0x1f)?;
                    }
                } else if !drawing_with_cache { self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags |= 0x40000; }
            }
        } else if self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags & 0x40000 != 0 {
            receiver.on_set_alpha(255)?;
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags &= !0x40000;
        }
        if !with_node {
            if parent_flags & 1 != 0 && cache.is_none() {
                let _not_empty = canvas.clip_rect(scroll[0] as f32, scroll[1] as f32,
                    scroll[0].wrapping_add(self.width()) as f32, scroll[1].wrapping_add(self.height()) as f32);
            }
            let clip = self.fields.lock().unwrap_or_else(|e| e.into_inner()).clip_bounds;
            if let Some(clip) = clip {
                let _not_empty = canvas.clip_rect(clip.left as f32, clip.top as f32, clip.right as f32, clip.bottom as f32);
            }
        }
        if with_node {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags &= !0x0020_0000;
            canvas.draw_render_node(Some(&node))?;
        }
        else if let Some(bitmap) = cache {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags &= !0x0020_0000;
            let paint = (layer_type != 0).then(|| self.fields.lock().unwrap_or_else(|e| e.into_inner()).layer_paint.clone()).flatten();
            if let Some(paint) = paint {
                paint.draw_bitmap(canvas, &bitmap, alpha)?;
            } else {
                let paint = {
                    let mut fields = parent.fields.lock().unwrap_or_else(|e| e.into_inner());
                    if fields.cache_paint.is_none() {
                        let mut paint = crate::native_graphics_paint::Paint::new(1)?;
                        paint.set_dither(false);
                        fields.cache_paint = Some(paint);
                    }
                    fields.cache_paint.clone().expect("cache Paint allocated")
                };
                let mut paint = paint;
                paint.set_alpha((alpha * 255.0) as i32)?;
                canvas.draw_bitmap_with_owner_paint(Some(&bitmap), 0.0, 0.0, paint.as_borrowed_native_handle())?;
            }
        }
        else if self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags & 0x80 != 0 {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags &= !0x0020_0000;
            receiver.dispatch_draw_in_read(canvas, read)?;
        }
        else { receiver.draw_in_read(canvas, read)?; }
        if restore_to >= 0 { canvas.restore_to_count(restore_to)?; }
        self.finish_tree_display_list();
        Ok(())
    }
}
