// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original ViewGroup constructor state and its actual null-AttributeSet style suffix.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{construction, ConstructorResources, View, ViewContext, ViewLayoutParamsReference,
    ViewObject, ViewReference};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::styleables as r;
use std::sync::{Arc, Mutex, Weak};

const FLAG_SHOW_CONTEXT_MENU_WITH_COORDS: i32 = 0x20000000;

// Original mChildren array identity can escape into a synchronous traversal.
// Growth replaces the array; insertion/removal mutates the selected same array.
// The separate short array guard never spans a virtual child operation.
type ChildArray = Arc<super::child_array::ChildSlots>;

pub(super) struct Fields {
    pub(super) flags: i32,
    pub(super) nested_scroll_axes: i32,
    pub(super) children: ChildArray,
    children_count: usize,
    pub(super) pre_sorted_children: Option<Arc<super::child_array::ChildList>>,
    child_transformation: Option<ChildTransformation>,
    persistent_drawing_cache: i32,
    pub(super) cache_paint: Option<crate::native_graphics_paint::Paint>,
    pub(super) layout_mode: i32,
    pub(super) transition: Option<Arc<crate::native_layout_transition::LayoutTransition>>,
    pub(super) hierarchy_listener: Option<Arc<crate::native_view::hierarchy_listeners::Listener>>,
    pub(super) transitioning_views: Option<Vec<Arc<dyn ViewObject>>>,
    pub(super) transient_indices: Option<Vec<i32>>,
    pub(super) layout_animation_controller: Option<crate::native_handler_runtime_owner::LooperLocalLease<native_application_abi::Reference>>,
    current_drag_start_event: Option<crate::native_handler_runtime_owner::LooperLocalLease<native_application_abi::Reference>>,
    pub(super) focused: Option<Arc<dyn ViewObject>>,
    pub(super) default_focus: Option<Arc<dyn ViewObject>>,
    focused_in_cluster: Option<Arc<dyn ViewObject>>,
    pub(super) first_touch_target: Option<Arc<super::touch_target::TouchTarget>>,
    pub(super) hover_targets: Vec<crate::native_view::ViewBinding>,
    pub(super) hovered_self: bool,
    // While attached, the child array already owns this target. Its detach
    // callback hides the tooltip and cancels timers even with no further hover.
    pub(super) tooltip_hover_target: Option<super::ViewWeakBinding>,
    pub(super) tooltip_hovered_self: bool,
    pub(super) layout_called_while_suppressed: bool,
    pub(super) suppress_layout: bool,
    children_interested_in_drag: Option<crate::native_handler_runtime_owner::LooperLocalLease<native_application_abi::Reference>>,
    is_interested_in_drag: bool,
    pub(super) disappearing_children: Option<Vec<Arc<dyn ViewObject>>>,
    pub(super) child_unhandled_key_listeners: i32,
    child_count_with_transient_state: i32,
    pub(super) last_touch_down_index: i32,
    pub(super) last_touch_down_time:i64,
    pub(super) last_touch_down_point:[f32;2],
    pub(super) insets_animation_dispatch_mode: i32,
}
struct ChildTransformation {
    matrix: crate::native_graphics_matrix_client::Matrix,
    clip: crate::native_rect::Rect, has_clip: bool, alpha: f32, transformation_type: i32,
}
impl super::ViewGroup {
    /// Sets the original flag selecting virtual getChildDrawingOrder ordering.
    pub fn set_children_drawing_order_enabled(&self,enabled:bool){self.set_boolean_flag(0x400,enabled);}
    pub(super) unsafe fn get_and_verify_preordered_index(&self,count:usize,position:usize,custom:bool)
        ->Result<usize,CallbackFailure>{
        if !custom{return Ok(position);}
        let index=match self.view.application_class().and_then(|class|
            class.get_child_drawing_order(&self.view,count as i32,position as i32)){
            Some(result)=>result?,None=>position as i32,
        };
        // The original helper checks only the upper childCount. Negative
        // values still fail at the following SAME backing array access.
        if index>=count as i32{return Err(native_throwable_sdk::index_out_of_bounds_message(Some(
            &format!("getChildDrawingOrder() returned invalid index {index} (child count is {count})")
                .to_utf16_vec())));}
        Ok(index as usize)
    }
    // Original lazy getChildTransformation().clear, without an animation owner.
    pub(super) fn clear_child_transformation(&self) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let transformation = fields.child_transformation.get_or_insert_with(|| ChildTransformation {
            matrix: crate::native_graphics_matrix_client::Matrix::new(),
            clip: crate::native_rect::Rect::default(), has_clip: false, alpha: 1.0, transformation_type: 3,
        });
        transformation.matrix.set_scale(1.0, 1.0);
        transformation.clip = crate::native_rect::Rect::default();
        transformation.has_clip = false;
        transformation.alpha = 1.0;
        transformation.transformation_type = 3;
    }
    pub(super) unsafe fn build_ordered_child_list(&self, read: &super::ViewReadLoan<'_>)
        -> Result<Option<super::child_array::ChildListLease>, CallbackFailure> {
        let count = self.child_count();
        if count <= 1 { return Ok(None); }
        let mut index = 0;
        let mut has_z = false;
        while index < self.child_count() {
            if self.with_child_at_loan(index, read.receiver, |child| {
                child.ok_or_else(native_throwable_sdk::null_pointer_failure)?.receiver.inherited_view().z()
            })? != 0.0 { has_z = true; break; }
            index += 1;
        }
        if !has_z { return Ok(None); }
        let parent = read.rooted()?;
        let ordered = loop {
            let existing = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.pre_sorted_children.clone()
            };
            if let Some(existing) = existing {
                let existing = existing.borrow(parent);
                existing.clear(); existing.reserve(count)?; break existing;
            }
            let created = super::child_array::ChildList::new(count)?;
            let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .pre_sorted_children.replace(created);
            drop(old);
        };
        let custom_order = self.boolean_flag(0x400);
        for index in 0..count {
            let child_index=self.get_and_verify_preordered_index(count,index,custom_order)?;
            let child = self.with_child_at_loan(child_index, read.receiver, |child| {
                child.cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)
            })?;
            let current_z = child.receiver.inherited_view().z()?;
            let mut insertion = index;
            while insertion > 0 {
                if ordered.with_child(insertion - 1, |preceding| preceding.inherited_view().z())?.partial_cmp(&current_z)
                    != Some(std::cmp::Ordering::Greater) { break; }
                insertion -= 1;
            }
            ordered.insert(insertion, child.rooted()?)?;
        }
        Ok(Some(ordered))
    }
}

impl ViewGroup {
    fn invalidate_child_in_parent_super(&self, location: Option<&Arc<Mutex<[i32; 2]>>>,
        dirty: Option<&Arc<Mutex<crate::native_rect::Rect>>>)
        -> Result<Option<Arc<dyn super::ViewParent>>, CallbackFailure> {
        if self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags & (0x20 | 0x8000) == 0 { return Ok(None); }
        let flags = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags;
        if flags & (0x80 | 0x10) != 0x80 {
            // Original argument evaluation reads location before dereferencing dirty.
            let offset = *location.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let scroll = self.view.scroll();
            let dirty = dirty.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            dirty.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .offset(offset[0].wrapping_sub(scroll[0]), offset[1].wrapping_sub(scroll[1]));
            let bounds = self.view.bounds();
            let clip = crate::native_rect::Rect { left: 0, top: 0,
                right: bounds[2].wrapping_sub(bounds[0]), bottom: bounds[3].wrapping_sub(bounds[1]) };
            let mut rect = dirty.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if flags & 1 == 0 { rect.union(clip); }
            if flags & 1 != 0 && !rect.intersect(clip) { *rect = crate::native_rect::Rect::default(); }
            drop(rect);
            *location.expect("original location dereferenced above").lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = [bounds[0], bounds[1]];
        } else {
            let bounds = self.view.bounds();
            let clip = crate::native_rect::Rect { left: 0, top: 0,
                right: bounds[2].wrapping_sub(bounds[0]), bottom: bounds[3].wrapping_sub(bounds[1]) };
            let dirty = dirty.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut rect = dirty.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if flags & 1 != 0 { *rect = clip; } else { rect.union(clip); }
            drop(rect);
            *location.ok_or_else(native_throwable_sdk::null_pointer_failure)?.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = [bounds[0], bounds[1]];
            self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags &= !0x20;
        }
        {
            let mut fields = self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.private_flags &= !0x8000;
            if fields.layer_type != 0 { fields.private_flags |= i32::MIN; }
        }
        self.view.parent()
    }
}

impl super::ViewParent for ViewGroup {
    #[allow(private_interfaces, reason = "The mode remains owned by Framework")]
    unsafe fn start_primary_action_mode(&self, child: &super::ViewReference,
        callback: Arc<dyn crate::native_toolbar::action_mode::Callback>)
        -> Result<Option<Arc<crate::native_toolbar::action_mode::StandaloneActionMode>>, CallbackFailure> {
        self.allocation()?.start_primary_action_mode_for_child(child, callback)
    }
    unsafe fn focus_search(&self, focused: &ViewReference, direction: i32) -> Result<Option<ViewReference>, CallbackFailure> {
        if self.view.is_root_namespace() { return self.find_next_focus(Some(focused), None, direction); }
        match self.view.parent()? {
            Some(parent) => parent.focus_search(focused, direction),
            None => Ok(None),
        }
    }

    unsafe fn request_child_rectangle_on_screen(&self, child: &ViewReference, rect: &mut [i32; 4],
        immediate: bool) -> Result<bool, CallbackFailure> {
        if let Some(class) = self.view.application_class() {
            if let Some(result) = class.request_child_rectangle_on_screen(&self.view, child, rect, immediate) {
                return result;
            }
        }
        self.view.reference()?.allocation()?.request_child_rectangle_on_screen(child, rect, immediate)
    }
    unsafe fn request_disallow_intercept_touch_event(&self,disallow:bool)->Result<(),CallbackFailure>{
        let source=self.view.reference()?;
        source.allocation()?.request_disallow_intercept_touch_event(disallow)
    }
    unsafe fn on_start_nested_scroll(&self, child: &ViewReference, target: &ViewReference,
        axes: i32) -> Result<bool, CallbackFailure> {
        self.dispatch_nested_parent(target, super::nested_scroll_callback_abi::Action::Start { child, axes }, None)
    }
    unsafe fn on_nested_scroll_accepted(&self, child: &ViewReference, target: &ViewReference,
        axes: i32) -> Result<(), CallbackFailure> {
        self.dispatch_nested_parent(target, super::nested_scroll_callback_abi::Action::Accepted { child, axes }, None).map(|_| ())
    }
    unsafe fn on_stop_nested_scroll(&self, target: &ViewReference) -> Result<(), CallbackFailure> {
        self.dispatch_nested_parent(target, super::nested_scroll_callback_abi::Action::Stop, None).map(|_| ())
    }
    unsafe fn on_nested_scroll(&self, target: &ViewReference, consumed: [i32; 2],
        unconsumed: [i32; 2]) -> Result<(), CallbackFailure> {
        self.dispatch_nested_parent(target, super::nested_scroll_callback_abi::Action::Scroll { consumed, unconsumed }, None).map(|_| ())
    }
    unsafe fn on_nested_pre_scroll(&self, target: &ViewReference, delta: [i32; 2],
        consumed: &mut [i32; 2]) -> Result<(), CallbackFailure> {
        self.dispatch_nested_parent(target, super::nested_scroll_callback_abi::Action::PreScroll { delta }, Some(consumed)).map(|_| ())
    }
    unsafe fn on_nested_fling(&self, target: &ViewReference, velocity: [f32; 2],
        consumed: bool) -> Result<bool, CallbackFailure> {
        self.dispatch_nested_parent(target, super::nested_scroll_callback_abi::Action::Fling { velocity, consumed }, None)
    }
    unsafe fn on_nested_pre_fling(&self, target: &ViewReference, velocity: [f32; 2])
        -> Result<bool, CallbackFailure> {
        self.dispatch_nested_parent(target, super::nested_scroll_callback_abi::Action::PreFling { velocity }, None)
    }
    fn field_view(&self) -> Option<Arc<View>> { Some(self.view.clone()) }
    unsafe fn request_child_focus(&self, child: &ViewReference, focused: Option<&ViewReference>)
        -> Result<(), CallbackFailure> {
        if let Some(focused) = focused.filter(|view| view.view().reveal_on_focus_hint()) {
            let receiver = self.view.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().and_then(Weak::upgrade);
            if let Some(scroll) = receiver.as_ref().and_then(|receiver| receiver.scroll_view_superclass()) {
                unsafe { scroll.reveal_descendant(focused)? };
            }
        }
        unsafe { self.request_child_focus_super(child, focused) }
    }
    unsafe fn clear_child_focus(&self,_child:&ViewReference)->Result<(),CallbackFailure>{self.clear_child_focus_super()}
    unsafe fn focusable_view_available(&self,view:&ViewReference)->Result<(),CallbackFailure>{self.focusable_view_available_super(view)}

    fn window_insets_controller_reference(&self)->Result<Option<native_application_abi::Reference>,CallbackFailure>{
        self.view.window_insets_controller_reference()
    }
    fn source_allocation_identity(&self) -> usize { Arc::as_ptr(&self.view) as usize }
    fn source_root_independent(&self)
        -> Result<native_application_abi::SourceLease, CallbackFailure> {
        Ok(self.view.reference()?.source_lease())
    }
    fn invalidate_child(&self, child: &super::View,
        dirty: &Arc<Mutex<crate::native_rect::Rect>>) -> Result<(), CallbackFailure> {
        unsafe { self.invalidate_child_internal(child, Some(dirty)) }
    }
    fn invalidate_child_nullable(&self, child: &super::View,
        dirty: Option<&Arc<Mutex<crate::native_rect::Rect>>>) -> Result<(), CallbackFailure> {
        unsafe { self.invalidate_child_internal(child, dirty) }
    }
    fn invalidate_child_in_parent(&self, location: Option<&Arc<Mutex<[i32; 2]>>>,
        dirty: Option<&Arc<Mutex<crate::native_rect::Rect>>>)
        -> Result<Option<Arc<dyn super::ViewParent>>, CallbackFailure> {
        let parentless = self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .parent.is_none();
        let Some(host) = parentless.then(|| self.view.overlay_host()).flatten() else {
            return self.invalidate_child_in_parent_super(location, dirty);
        };
        let location = location.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let offset = *location.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let dirty = dirty.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bounds = {
            let mut rect = dirty.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            rect.offset(offset[0], offset[1]);
            [rect.left, rect.top, rect.right, rect.bottom]
        };
        if let Some(group) = host.reference()?.allocation()?.inherited_group() {
            *location.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = [0, 0];
            self.invalidate_child_in_parent_super(Some(location), Some(dirty))?;
            return super::ViewParent::invalidate_child_in_parent(group.as_ref(), Some(location), Some(dirty));
        }
        self.view.invalidate_rect(bounds)?;
        Ok(None)
    }
    fn on_descendant_invalidated(&self, _child: &super::View,
        target: &super::View) -> Result<(), CallbackFailure> {
        let parentless = self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .parent.is_none();
        if let Some(host) = parentless.then(|| self.view.overlay_host()).flatten() {
            if let Some(group) = host.reference()?.allocation()?.inherited_group() {
                super::ViewParent::on_descendant_invalidated(group.as_ref(), &host, target)?;
            } else {
                return self.view.invalidate();
            }
        }
        let animation = target.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags & 0x40;
        self.view.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags |= animation;
        let dirty = target.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags & !0x0020_0000 != 0;
        if dirty {
            let mut fields = self.view.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.private_flags = (fields.private_flags & !0x0020_0000) | 0x0020_0000;
            fields.private_flags &= !0x8000;
        }
        let software = {
            let mut fields = self.view.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.layer_type == 1 {
                fields.private_flags |= i32::MIN | 0x0020_0000;
                true
            } else { false }
        };
        if let Some(parent) = self.view.parent()? {
            parent.on_descendant_invalidated(&self.view, if software { &self.view } else { target })?;
        }
        Ok(())
    }
    fn on_descendant_unbuffered_requested(&self) -> Result<(), CallbackFailure> {
        let focused = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .focused.clone();
        let focused_source = focused.as_ref().map_or(0, |child|
            child.inherited_view().unbuffered_input_source() & !2);
        self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .unbuffered_input_source = focused_source;
        // Original loop rereads mChildrenCount and each live child. Pointer
        // requests propagate independently of which child currently has focus.
        let mut index = 0;
        while index < self.child_count() {
            if self.with_child_at(index, |child| Ok(child.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .inherited_view().unbuffered_input_source() & 2 != 0))? {
                self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .unbuffered_input_source |= 2;
                break;
            }
            index += 1;
        }
        if let Some(parent) = self.view.parent()? {
            parent.on_descendant_unbuffered_requested()?;
        }
        Ok(())
    }
    fn can_resolve_layout_direction(&self) -> Result<bool, CallbackFailure> {
        self.view.can_resolve_layout_direction()
    }
    fn is_layout_direction_resolved(&self) -> bool { self.view.is_layout_direction_resolved() }
    fn layout_direction(&self) -> Result<i32, CallbackFailure> { self.view.layout_direction() }
    fn can_resolve_text_direction(&self) -> Result<bool, CallbackFailure> {
        self.view.can_resolve_text_direction()
    }
    fn is_text_direction_resolved(&self) -> bool { self.view.is_text_direction_resolved() }
    fn text_direction(&self) -> i32 { self.view.text_direction() }
    fn can_resolve_text_alignment(&self) -> Result<bool, CallbackFailure> {
        self.view.can_resolve_text_alignment()
    }
    fn is_text_alignment_resolved(&self) -> bool { self.view.is_text_alignment_resolved() }
    fn text_alignment(&self) -> i32 { self.view.text_alignment() }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> {
        self.self_reference.upgrade()
    }
    fn root_scroll_y(&self) -> Option<i32> { None }
    unsafe fn child_visible_rect(&self, child: &super::View,
        rect: &mut crate::native_rect::Rect, mut offset: Option<&mut [i32; 2]>)
        -> Result<bool, CallbackFailure> {
        let mut transformed = [rect.left as f32, rect.top as f32, rect.right as f32, rect.bottom as f32];
        child.map_visible_rect(&mut transformed)?;
        let child_bounds = child.bounds();
        let scroll = self.view.scroll();
        let dx = child_bounds[0].wrapping_sub(scroll[0]);
        let dy = child_bounds[1].wrapping_sub(scroll[1]);
        transformed[0] += dx as f32; transformed[2] += dx as f32;
        transformed[1] += dy as f32; transformed[3] += dy as f32;
        if let Some(point) = offset.as_deref_mut() {
            let node = child.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .render_node.clone().ok_or_else(|| construction::unpaired("View constructor RenderNode"))?;
            if !node.has_identity_matrix() {
                let mut position = [[point[0] as f32, point[1] as f32]];
                node.map_points_for_view(&mut position);
                *point =
                    [super::round_location(position[0][0]), super::round_location(position[0][1])];
            }
            point[0] = point[0].wrapping_add(dx); point[1] = point[1].wrapping_add(dy);
        }
        let bounds = self.view.bounds();
        let width = bounds[2].wrapping_sub(bounds[0]);
        let height = bounds[3].wrapping_sub(bounds[1]);
        let parent = self.view.parent()?;
        let mut visible = true;
        if parent.is_none() || parent.as_ref().and_then(|parent| parent.inherited_group())
            .map_or(false, |group| group.boolean_flag(1)) {
            visible = intersect_float_rect(&mut transformed, [0.0, 0.0, width as f32, height as f32]);
        }
        if visible && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .flags & 0x22 == 0x22 {
            let padding = self.view.padding();
            visible = intersect_float_rect(&mut transformed, [padding[0] as f32, padding[1] as f32,
                width.wrapping_sub(padding[2]) as f32, height.wrapping_sub(padding[3]) as f32]);
        }
        if visible {
            let clip = self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clip_bounds;
            if let Some(clip) = clip {
                visible = intersect_float_rect(&mut transformed, [clip.left as f32, clip.top as f32,
                    clip.right as f32, clip.bottom as f32]);
            }
        }
        *rect =
            crate::native_rect::Rect { left: transformed[0].floor() as i32,
            top: transformed[1].floor() as i32, right: transformed[2].ceil() as i32,
            bottom: transformed[3].ceil() as i32 };
        if visible {
            if let Some(parent) = parent {
                // The original synchronous call borrows this same parent View;
                // scratch changes remain visible before the call and its failure.
                return parent.child_visible_rect(&self.view, rect, offset);
            }
        }
        Ok(visible)
    }
    fn recompute_view_attributes(&self, _child: &super::View) -> Result<(), CallbackFailure> {
        let parent = {
            let fields = self.view.fields.lock().unwrap_or_else(|error| error.into_inner());
            match &fields.attach_info {
                Some(info) if !info.recompute_global_attributes
                    .load(std::sync::atomic::Ordering::Relaxed) => fields.parent.clone(),
                _ => None,
            }
        };
        if let Some(parent) = parent {
            let parent = parent.upgrade()
                .ok_or_else(|| CallbackFailure::new(super::ReleasedViewParent))?;
            parent.recompute_view_attributes(&self.view)?;
        }
        Ok(())
    }

    fn is_layout_requested(&self) -> Result<bool, CallbackFailure> {
        Ok(self.view.is_layout_requested())
    }

    fn request_layout(&self) -> Result<(), CallbackFailure> { self.view.request_layout() }

    fn request_fit_system_windows(&self) -> Result<(), CallbackFailure> {
        self.view.request_apply_insets()
    }

    fn child_has_transient_state_changed(&self, _child: &super::View, has_state: bool)
        -> Result<(), CallbackFailure> {
        let old = self.has_transient_state();
        {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.child_count_with_transient_state = if has_state {
                fields.child_count_with_transient_state.wrapping_add(1)
            } else { fields.child_count_with_transient_state.wrapping_sub(1) };
        }
        let new = self.has_transient_state();
        if let Some(parent) = self.view.parent()? {
            if old != new { parent.child_has_transient_state_changed(&self.view, new)?; }
        }
        Ok(())
    }
    fn child_drawable_state_changed(&self, _child: &super::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        if self.boolean_flag(0x2000) {
            // The original group asks its own actual virtual receiver to refresh.
            unsafe { self.view.reference()?.allocation()?.refresh_drawable_state()?; }
        }
        Ok(())
    }
}

// Original mapRect writes the shared floating scratch before floor/ceil writes
// the same dirty Rect. Matrix/Rect locks cover only the mature numeric operation.
fn map_invalidation_rect(matrix: &Arc<Mutex<crate::native_graphics_matrix_client::Matrix>>,
    transform: &Arc<Mutex<crate::native_graphics_matrix_client::RectF>>,
    dirty: &Arc<Mutex<crate::native_rect::Rect>>) {
    let mut rect = transform.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    matrix.lock().unwrap_or_else(std::sync::PoisonError::into_inner).map_rect(&mut rect);
    let bounds = crate::native_rect::Rect { left: rect.left.floor() as i32, top: rect.top.floor() as i32,
        right: rect.right.ceil() as i32, bottom: rect.bottom.ceil() as i32 };
    drop(rect);
    *dirty.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = bounds;
}

// Same RectF.intersect: a failed intersection leaves the source rectangle unchanged.
fn intersect_float_rect(rect: &mut [f32; 4], clip: [f32; 4]) -> bool {
    if rect[0] < clip[2] && clip[0] < rect[2] && rect[1] < clip[3] && clip[1] < rect[3] {
        if rect[0] < clip[0] { rect[0] = clip[0]; }
        if rect[1] < clip[1] { rect[1] = clip[1]; }
        if rect[2] > clip[2] { rect[2] = clip[2]; }
        if rect[3] > clip[3] { rect[3] = clip[3]; }
        true
    } else { false }
}

impl ViewGroup {
    /// Original ViewGroup.onAttachedToWindow superclass body. Layout-mode
    /// invalidation follows successful View attachment, not a finally block.
    /// # Safety
    /// Same complete class/main owner and component through View callbacks.
    pub unsafe fn on_attached_to_window_super<O: ViewObject + ?Sized>(&self, receiver: &O,
        read: &super::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        self.view.on_attached_to_window_super(receiver, read)?;
        self.clear_cached_layout_mode();
        Ok(())
    }
    /// Original ViewGroup.onDetachedFromWindow; View's protected super is empty.
    /// This is separate from the later package-private/internal View cleanup.
    pub fn on_detached_from_window_super(&self) { self.clear_cached_layout_mode(); }
    fn clear_cached_layout_mode(&self) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.flags & 0x800000 == 0 { fields.layout_mode = -1; }
    }

    unsafe fn invalidate_child_internal(&self, child: &View,
        dirty: Option<&Arc<Mutex<crate::native_rect::Rect>>>) -> Result<(), CallbackFailure> {
        let Some(attach) = self.view.attach_info() else { return Ok(()); };
        if attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hardware_accelerated {
            return super::ViewParent::on_descendant_invalidated(self, child, child);
        }
        let animation = child.draw_animation_flag();
        let matrix = child.get_matrix()?;
        if child.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).layer_type != 0 {
            let mut fields = self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.private_flags |= i32::MIN;
            fields.private_flags &= !0x8000;
        }
        let (location, transform) = {
            let fields = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.invalidate_child_location.clone(), fields.tmp_transform_rect.clone())
        };
        let bounds = child.bounds();
        *location.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = [bounds[0], bounds[1]];
        if !matrix.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_identity()
            || self.boolean_flag(0x800) {
            let rect = *dirty.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            *transform.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                crate::native_graphics_matrix_client::RectF { left: rect.left as f32, top: rect.top as f32,
                    right: rect.right as f32, bottom: rect.bottom as f32 };
            if self.boolean_flag(0x800) {
                // No selected Home class enables/produces a static Transformation.
                // Do not invent getChildStaticTransformation/preConcat success if it arrives.
                return Err(construction::unpaired("ViewGroup getChildStaticTransformation"));
            }
            map_invalidation_rect(&matrix, &transform, dirty.expect("original dirty dereferenced"));
        }
        let mut parent: Option<Arc<dyn super::ViewParent>> = Some(self.self_reference.upgrade()
            .ok_or_else(|| construction::unpaired("released ViewGroup invalidation owner"))?);
        while let Some(current) = parent {
            let view = current.inherited_group().map(|group| group.view.clone());
            if animation {
                if let Some(view) = &view {
                    view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags |= 0x40;
                } else { current.mark_root_is_animating(); }
            }
            if let Some(view) = &view {
                let mut fields = view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if fields.private_flags & 0x0020_0000 != 0x0020_0000 {
                    fields.private_flags = (fields.private_flags & !0x0020_0000) | 0x0020_0000;
                }
            }
            // Same location/dirty aliases cross the original virtual parent call.
            parent = current.invalidate_child_in_parent(Some(&location), dirty)?;
            if let Some(view) = view {
                let matrix = view.get_matrix()?;
                if !matrix.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_identity() {
                    let dirty = dirty.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let rect = *dirty.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    *transform.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                        crate::native_graphics_matrix_client::RectF { left: rect.left as f32, top: rect.top as f32,
                            right: rect.right as f32, bottom: rect.bottom as f32 };
                    map_invalidation_rect(&matrix, &transform, dirty);
                }
            }
        }
        Ok(())
    }
    pub(super) unsafe fn dispatch_visibility_changed_children(&self,
        changed: &super::ViewReadLoan<'_>, visibility: i32, read: &super::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let (children, count) = self.rooted_child_array_in_read(Some(read.receiver))?;
        for index in 0..count {
            children.with_child_in_read(index, |child, source| child.dispatch_visibility_changed(changed, visibility,
                &super::ViewReadLoan::new(source.ok_or_else(|| construction::unpaired("visibility child lacks selected read"))?)))?;
        }
        Ok(())
    }
    pub(super) fn child_visibility_changed(&self, visibility: i32) -> Result<(), CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.transition.is_some() {
            return Err(construction::unpaired("ViewGroup onChildVisibilityChanged LayoutTransition"));
        }
        if visibility == 0 && fields.current_drag_start_event.is_some() {
            return Err(construction::unpaired("ViewGroup onChildVisibilityChanged active drag"));
        }
        Ok(())
    }
    pub(super) unsafe fn dispatch_window_visibility_changed_children(&self, visibility: i32,
        read: Option<&super::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        let (children, count) = self.rooted_child_array_in_read(read.map(|read| read.receiver))?;
        for index in 0..count {
            children.with_child_in_read(index, |child, source|
                child.dispatch_window_visibility_changed(visibility, source.map(super::ViewReadLoan::new).as_ref()))?;
        }
        Ok(())
    }
    pub(super) unsafe fn dispatch_visibility_aggregated_children(&self, visible: bool,
        read: Option<&super::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        let (children, count) = self.rooted_child_array_in_read(read.map(|read| read.receiver))?;
        for index in 0..count {
            children.with_child_in_read(index, |child, source| {
                if child.inherited_view().visibility() == 0 {
                    child.dispatch_visibility_aggregated(visible, source.map(super::ViewReadLoan::new).as_ref())?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }
    pub(super) unsafe fn dispatch_display_hint_children(&self, hint: i32,
        read: Option<&super::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        let (children, count) = self.rooted_child_array_in_read(read.map(|read| read.receiver))?;
        for index in 0..count {
            children.with_child_in_read(index, |child, source| {
                child.dispatch_display_hint(hint, source.map(super::ViewReadLoan::new).as_ref())
            })?;
        }
        Ok(())
    }
    /// Original lazily inherited layout mode and same explicit-mode flag.
    pub fn layout_mode(&self) -> Result<i32, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout_mode == -1 {
            let parent = self.view.parent()?.and_then(|parent| parent.inherited_group());
            let inherited = match parent { Some(parent) => parent.layout_mode()?, None => 0 };
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.layout_mode = inherited;
            fields.flags &= !0x800000;
        }
        Ok(self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout_mode)
    }
    #[inline(always)]
    pub(super) unsafe fn dispatch_detached_from_window_super<O: ViewObject + ?Sized>(&self,
        receiver: &O, read: &super::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.dispatch_detached_from_window_super_shared(receiver.as_view_object(), read)
    }
    #[inline(never)]
    unsafe fn dispatch_detached_from_window_super_shared(&self,
        receiver: &dyn ViewObject, read: &super::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.cancel_and_clear_touch_targets(receiver,None)?;
        unsafe { self.exit_hover_targets(&read.rooted()?)? };
        unsafe { self.exit_tooltip_hover_targets(&read.rooted()?)? };
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .layout_called_while_suppressed = false;
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .children_interested_in_drag.take();
        drop(retired);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_interested_in_drag = false;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_drag_start_event.is_some() {
            return Err(construction::unpaired("ViewGroup current DragEvent recycle"));
        }
        let (children, count) = self.rooted_child_array_in_read(Some(read.receiver))?;
        for index in 0..count {
            children.with_child_in_read(index, |child, source| child.dispatch_detached_from_window(
                &super::ViewReadLoan::new(source.ok_or_else(|| construction::unpaired("detaching child lacks selected read"))?)))?;
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .disappearing_children.as_ref().map_or(false, |children| !children.is_empty()) {
            return Err(construction::unpaired("ViewGroup.clearDisappearingChildren"));
        }
        let transient_count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .transient_indices.as_ref().map_or(0, Vec::len);
        if transient_count != 0 { return Err(construction::unpaired("ViewGroup transient detach dispatch")); }
        self.view.dispatch_detached_from_window_super(receiver, read)
    }
    #[inline(always)]
    pub(super) unsafe fn dispatch_attached_to_window_super<O: ViewObject + ?Sized>(&self,
        receiver: &O, info: &Arc<super::AttachInfo>, visibility: i32, read: &super::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        self.dispatch_attached_to_window_super_shared(receiver.as_view_object(), info, visibility, read)
    }
    #[inline(never)]
    unsafe fn dispatch_attached_to_window_super_shared(&self,
        receiver: &dyn ViewObject, info: &Arc<super::AttachInfo>, visibility: i32, read: &super::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags |= 0x400000;
        self.view.dispatch_attached_to_window_super(receiver, info, visibility, read)?;
        // Not a finally: an original superclass failure leaves this flag set.
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags &= !0x400000;
        let (children, count) = self.rooted_child_array_in_read(Some(read.receiver))?;
        for index in 0..count {
            children.with_child_in_read(index, |child, source| {
                let child_visibility = child.inherited_view().visibility();
                child.dispatch_attached_to_window(info, visibility.max(child_visibility),
                    &super::ViewReadLoan::new(source.ok_or_else(|| construction::unpaired("attaching child lacks selected read"))?))
            })?;
        }
        let transient_count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .transient_indices.as_ref().map_or(0, Vec::len);
        if transient_count != 0 {
            return Err(construction::unpaired("ViewGroup transient View attach dispatch"));
        }
        Ok(())
    }

    pub(super) unsafe fn dispatch_temporary_detach_children(&self,
        read: &super::ViewReadLoan<'_>, start: bool) -> Result<(), CallbackFailure> {
        let (children, count) = self.rooted_child_array_in_read(Some(read.receiver))?;
        for index in 0..count {
            children.with_child_in_read(index, |child, source| {
                let child_read = super::ViewReadLoan::new(source.ok_or_else(native_throwable_sdk::null_pointer_failure)?);
                if start {
                    child.dispatch_start_temporary_detach(&child_read)
                } else {
                    child.dispatch_finish_temporary_detach(&child_read)
                }
            })?;
        }
        Ok(())
    }

    /// Same ViewGroup child order as resetSubtreeAutofillIds in AOSP.
    pub(super) fn reset_subtree_autofill_ids(&self) -> Result<(), CallbackFailure> {
        let (children, count) = self.rooted_child_array_in_read(None)?;
        for index in 0..count {
            children.with_child_in_read(index, |child, _| {
                View::reset_subtree_autofill_ids(child.as_ref())
            })?;
        }
        Ok(())
    }

    pub(super) unsafe fn jump_drawables_to_current_state_children(&self,
        source: Option<&super::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        // super has returned. Capture this SAME original array/count now and
        // read each live nullable slot at its original turn. Reuse only the
        // already-completed actual receiver and its paired old-array source.
        let (children, count) = self.rooted_child_array_in_read(source.map(|read| read.receiver))?;
        for index in 0..count {
            children.with_child_in_read(index, |child, source|
                child.jump_drawables_to_current_state(source.map(super::ViewReadLoan::new).as_ref()))?;
        }
        Ok(())
    }

    #[inline(always)]
    pub(crate) unsafe fn drawable_state_changed_super<O: super::ViewObject + ?Sized>(&self, receiver: &O,
        source: Option<&super::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        self.drawable_state_changed_super_shared(receiver.as_view_object(), source)
    }
    #[inline(never)]
    unsafe fn drawable_state_changed_super_shared(&self, receiver: &dyn ViewObject,
        source: Option<&super::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        self.view.constructor_drawable_state_changed_in_source(receiver, source)?;
        if self.boolean_flag(0x10000) {
            if self.boolean_flag(0x2000) {
                return Err(native_throwable_sdk::illegal_state_message(Some(
                    &"addStateFromChildren cannot be enabled if a child has duplicateParentState set to true"
                        .to_utf16_vec())));
            }
            let (children, count) = self.rooted_child_array_in_read(source.map(|read| read.receiver))?;
            for index in 0..count {
                children.with_child_in_read(index, |child, source| {
                    let duplicate = child.inherited_view().fields.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 0x0040_0000 != 0;
                    if duplicate { child.refresh_drawable_state_in_source(source.map(super::ViewReadLoan::new).as_ref())?; }
                    Ok(())
                })?;
            }
        }
        Ok(())
    }

    /// Original super first, then fixed child count with live getChildAt reads.
    /// # Safety
    /// Same original main hierarchy and whole component/image are retained;
    /// no group/array field guard spans a child virtual call.
    pub unsafe fn destroy_hardware_resources_super(&self) -> Result<(), CallbackFailure> {
        self.view.destroy_hardware_resources_super()?;
        let count = self.child_count();
        for index in 0..count {
            self.with_child_at(index, |child|
                child.ok_or_else(native_throwable_sdk::null_pointer_failure)?.destroy_hardware_resources())?;
        }
        Ok(())
    }
}

/// One original ViewGroup allocation, sharing its inherited View with FrameLayout/Decor.
#[repr(transparent)]
pub struct ViewGroup {
    storage: std::mem::ManuallyDrop<ViewGroupData>,
}

// Keep the original fields in one owner-local destructor. Arc consumers only
// retire this transparent holder; no extra allocation or lifetime edge is added.
#[doc(hidden)]
pub struct ViewGroupData {
    pub(super) transition_listener:Arc<dyn crate::native_view::LayoutTransitionListener>,
    self_reference: Weak<ViewGroup>,
    pub(super) view: Arc<View>,
    pub(super) fields: Mutex<Fields>,
}

impl std::ops::Deref for ViewGroup {
    type Target = ViewGroupData;
    #[inline(always)]
    fn deref(&self) -> &ViewGroupData { &self.storage }
}
impl std::ops::DerefMut for ViewGroup {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut ViewGroupData { &mut self.storage }
}
impl Drop for ViewGroup {
    #[inline(never)]
    fn drop(&mut self) {
        // Initialized once at construction and retired exactly once here.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}
impl Drop for ViewGroupData {
    fn drop(&mut self) {
        // Root/WMG owns every active attached hierarchy. Do not disguise loss
        // of such an owner as an ordinary detach or invoke Android callbacks.
        if self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).attach_info.is_some() {
            return;
        }
        let identity = self as *const Self as usize;
        let fields = self.fields.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner);
        let count = fields.children.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in 0..count {
            let child = fields.children.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned().flatten();
            if let Some(child) = child { child.inherited_view().retire_unmounted_parent(identity); }
        }
        // Removed/transitioning children and focus aliases may outlive their
        // array slot. The identity check preserves an already changed parent.
        for child in fields.transitioning_views.iter().chain(fields.disappearing_children.iter()).flatten() {
            child.inherited_view().retire_unmounted_parent(identity);
        }
        for child in [&fields.focused, &fields.default_focus, &fields.focused_in_cluster].into_iter().flatten() {
            child.inherited_view().retire_unmounted_parent(identity);
        }
    }
}
impl ViewObject for ViewGroup {
    unsafe fn on_layout(&self, changed: bool, left: i32, top: i32, right: i32, bottom: i32)
        -> Result<(), CallbackFailure> {
        if let Some(result)=self.view.application_class().and_then(|class|
            class.on_layout(&self.view,changed,[left,top,right,bottom])){return result;}
        Err(construction::unpaired("abstract ViewGroup.onLayout without concrete allocation"))
    }
    fn inherited_view(&self) -> Arc<View> { self.view.clone() }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> {
        Some(self.self_reference.upgrade().expect("live original ViewGroup allocation"))
    }
    fn group_layout(&self) -> Option<&dyn super::ViewGroupLayout> { Some(self) }
    fn on_finish_inflate(&self) -> Result<(), CallbackFailure> {
        if let Some(result)=unsafe{self.view.application_class().and_then(|class|
            class.on_finish_inflate(&self.view))}{return result;}
        // ViewGroup inherits the original empty View body.
        Ok(())
    }
    fn on_set_alpha(&self, alpha: i32) -> Result<bool, CallbackFailure> {
        unsafe{self.view.application_class().and_then(|class|
            class.on_set_alpha(&self.view,alpha)).unwrap_or(Ok(false))}
    }
    fn has_transient_state(&self) -> bool { self.has_transient_state() }
    fn resolve_layout_params(&self) -> Result<(), CallbackFailure> {
        self.resolve_layout_params_super()
    }
    fn resolve_layout_params_in_read(&self, read: &super::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.resolve_layout_params_super_in_read(Some(read))
    }
    unsafe fn invalidate_drawable(&self, who: *const std::ffi::c_void)
        -> Result<(), CallbackFailure> { self.view.invalidate_drawable_class(who) }
}
impl super::ViewGroupLayout for ViewGroup {
    fn default_layout_params(&self)->Result<Option<Arc<dyn super::LayoutParamsObject>>,CallbackFailure>{
        if let Some(result)=unsafe{self.view.application_class().and_then(|class|
            class.default_layout_params(&self.view))}{return result;}
        // CellLayout inherits this original ViewGroup method unchanged.
        Ok(Some(Arc::new(super::LayoutParams::new(-2,-2))))
    }
    fn on_view_added(&self,child:&Arc<dyn ViewObject>, source:Option<&super::ViewReference>, child_source:Option<&super::ViewReference>)->Result<(),CallbackFailure>{
        unsafe{self.view.application_class().and_then(|class|
            class.on_view_added(&self.view,child,source,child_source)).unwrap_or(Ok(()))}
    }
    fn on_view_removed(&self, child: &Arc<dyn ViewObject>, source:Option<&super::ViewReference>, child_source:Option<&super::ViewReference>) -> Result<(), CallbackFailure> {
        if let Some(result)=unsafe{self.view.application_class().and_then(|class|
            class.on_view_removed(&self.view,child,source,child_source))}{return result;}
        // Original ViewGroup.onViewRemoved has an empty superclass body.
        Ok(())
    }
    unsafe fn generate_layout_params(&self, parser: &mut native_system_resources_client::XmlResourceParser)
        -> Result<Arc<dyn super::LayoutParamsObject>, CallbackFailure> {
        if let Some(result)=self.view.application_class().and_then(|class|
            class.generate_layout_params(&self.view,parser)){return result;}
        let context = self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(super::LayoutParams::new_xml(context.as_ref(), parser)?)
    }
    fn check_layout_params(&self, params: &Arc<dyn super::LayoutParamsObject>) -> Result<bool,CallbackFailure> {
        if let Some(result)=unsafe{self.view.application_class().and_then(|class|
            class.check_layout_params(&self.view,params.clone()))}{return result;}
        // The typed argument has passed the original non-null check.
        Ok(true)
    }
    fn copy_layout_params(&self, params: &Arc<dyn super::LayoutParamsObject>)
        -> Result<Arc<dyn super::LayoutParamsObject>, CallbackFailure> {
        if let Some(result)=unsafe{self.view.application_class().and_then(|class|
            class.copy_layout_params(&self.view,params.clone()))}{return result;}
        Ok(Arc::new(super::LayoutParams::copy_of(params.base())))
    }
}
impl ViewGroup {
    /// Original ViewGroup override: superclass parameters first, then a
    /// captured count with live getChildAt and each actual virtual child call.
    pub fn resolve_layout_params_super(&self) -> Result<(), CallbackFailure> {
        self.resolve_layout_params_super_in_read(None)
    }
    /// Use the same functional receiver for synchronous child calls; only an
    /// independent entry without a source obtains its own complete receiver.
    pub fn resolve_layout_params_super_in_read(&self, source: Option<&super::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        self.view.resolve_layout_params_super()?;
        let count = self.child_count();
        if count == 0 { return Ok(()); }
        let dispatch = |read: &super::ViewReadLoan<'_>| {
            if !std::ptr::eq(read.view(), self.view.as_ref()) {
                return Err(construction::unpaired("LayoutParams read names another ViewGroup"));
            }
            for index in 0..count {
                unsafe { self.with_child_at_loan(index, read.receiver, |child| {
                    let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    child.allocation()?.resolve_layout_params_in_read(&super::ViewReadLoan::new(child))
                })?; }
            }
            Ok(())
        };
        match source { Some(read) => dispatch(read), None => self.view.reference()?.with_read(dispatch) }
    }
    /// Same original ViewGroup RTL override; unchanged parent resolution
    /// returns false without resolving children or creating another snapshot.
    /// # Safety
    /// Same main hierarchy/component and whole concrete child allocations;
    /// no added field/array lock spans a child callback or its final release.
    pub(super) unsafe fn resolve_rtl_properties_if_needed_super(&self,
        source: Option<&super::ViewReadLoan<'_>>) -> Result<bool, CallbackFailure> {
        let resolved = self.view.resolve_rtl_properties_if_needed_super(source)?;
        if resolved {
            let count = self.child_count();
            let dispatch = |read: &super::ViewReadLoan<'_>| {
                if !std::ptr::eq(read.view(), self.view.as_ref()) {
                    return Err(construction::unpaired("RTL read names another ViewGroup"));
                }
                for index in 0..count {
                    self.with_child_at_loan(index, read.receiver, |child| {
                        let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        if child.receiver.inherited_view().is_layout_direction_inherited() {
                            child.allocation()?.resolve_rtl_properties_if_needed(Some(&super::ViewReadLoan::new(child)))?;
                        }
                        Ok(())
                    })?;
                }
                Ok(())
            };
            if count != 0 { match source { Some(read) => dispatch(read)?, None => self.view.reference()?.with_read(dispatch)? } }
        }
        Ok(resolved)
    }
    /// Original mFocused traversal after View.findFocus checked this group's own
    /// focused flag. The child remains the same complete class/Context allocation.
    pub fn find_focus(&self) -> Result<Option<super::ViewReference>, CallbackFailure> {
        let focused = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .focused.clone();
        match focused {
            Some(focused) => focused.inherited_view().reference()?.find_focus(),
            None => Ok(None),
        }
    }

    /// Original offsetDescendantRectToMyCoords without clipping. Coordinates are
    /// content coordinates and use the live parent chain's bounds and scroll.
    pub(crate) fn offset_descendant_rect_to_my_coords(&self, descendant: &Arc<View>,
        rect: &mut [i32; 4]) -> Result<(), CallbackFailure> {
        self.offset_rect_between_parent_and_child(descendant, rect, false)
    }

    /// Original offsetRectIntoDescendantCoords without clipping.
    pub(crate) fn offset_rect_into_descendant_coords(&self, descendant: &Arc<View>,
        rect: &mut [i32; 4]) -> Result<(), CallbackFailure> {
        self.offset_rect_between_parent_and_child(descendant, rect, true)
    }

    fn offset_rect_between_parent_and_child(&self, descendant: &Arc<View>,
        rect: &mut [i32; 4], into_child: bool) -> Result<(), CallbackFailure> {
        let mut current = descendant.clone();
        while !Arc::ptr_eq(&current, &self.view) {
            let parent = current.parent()?.and_then(|parent| parent.field_view())
                .ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
                    crate::native_view::declaration_name!("parameter must be a descendant of this view"))))?;
            if into_child {
                current.offset_parent_rect_into_content(rect);
            } else {
                current.offset_content_rect_into_parent(rect);
            }
            current = parent;
        }
        Ok(())
    }

    /// Original virtual query includes the same group's live child transient count.
    pub fn has_transient_state(&self) -> bool {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).child_count_with_transient_state > 0
            || self.view.has_transient_state()
    }
    /// ViewGroup(Context) calls the actual four-argument View superclass, then
    /// initViewGroup, then its own independently obtained ViewGroup attributes.
    /// # Safety
    /// Context overrides run synchronously on their original calling owner; its actual
    /// component/image is rooted through construction.
    pub unsafe fn new_context(context: Arc<dyn ViewContext>, class_name: &[u16],
        ids: &ConstructorResources) -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled(context, class_name, ids, None, 0, None, [0, 0])
    }

    /// Original compiled-XML ViewGroup construction; both superclass and this
    /// style suffix use the same current XmlBlock parser rather than a null alias.
    /// # Safety
    /// This original Context/image and START_TAG stay live on the inflater caller.
    pub unsafe fn new_styled_xml(context: Arc<dyn ViewContext>, class_name: &[u16],
        ids: &ConstructorResources, parser: &mut native_system_resources_client::XmlResourceParser,
        source_layout_id: u32) -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled(context, class_name, ids, Some(parser), source_layout_id, None, [0, 0])
    }

    /// Original four-argument superclass style for nullable or actual XML attrs.
    /// The same defaults are passed to View and the independent ViewGroup suffix.
    /// # Safety
    /// Retain the original Context/component, parser and constructor owner.
    pub unsafe fn new_styled_with_style(context: Arc<dyn ViewContext>, class_name: &[u16],
        ids: &ConstructorResources, parser: Option<&mut native_system_resources_client::XmlResourceParser>,
        source_layout_id: u32, style: [u32; 2]) -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled(context, class_name, ids, parser, source_layout_id, None, style)
    }

    /// Original superclass construction with this FrameLayout/Decor's real
    /// overridden methods, invoked at the View attribute call sites themselves.
    /// # Safety
    /// The overrides and XML cursor remain on this constructor's original stack.
    pub unsafe fn new_styled_with_overrides(context: Arc<dyn ViewContext>, class_name: &[u16],
        ids: &ConstructorResources, parser: Option<&mut native_system_resources_client::XmlResourceParser>,
        source_layout_id: u32, overrides: &dyn super::ViewConstructorOverrides)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled(context, class_name, ids, parser, source_layout_id, Some(overrides), [0, 0])
    }
    /// Same original styled ViewGroup constructor with an APP declaring facet.
    /// No concrete group is replaced with FrameLayout, nor is an abstract
    /// onLayout allowed to report a successful empty layout.
    /// # Safety
    /// Same constructor stack, original XML/Context and actual class overrides.
    pub unsafe fn new_styled_with_style_and_overrides(context:Arc<dyn ViewContext>,class_name:&[u16],
        ids:&ConstructorResources,parser:Option<&mut native_system_resources_client::XmlResourceParser>,
        source_layout_id:u32,style:[u32;2],overrides:&dyn super::ViewConstructorOverrides)
        ->Result<Arc<Self>,CallbackFailure>{
        Self::new_styled(context,class_name,ids,parser,source_layout_id,Some(overrides),style)
    }

    unsafe fn new_styled(context: Arc<dyn ViewContext>, class_name: &[u16],
        ids: &ConstructorResources, mut parser: Option<&mut native_system_resources_client::XmlResourceParser>,
        source_layout_id: u32, overrides: Option<&dyn super::ViewConstructorOverrides>, style: [u32; 2])
        -> Result<Arc<Self>, CallbackFailure> {
        let view = match overrides {
            Some(overrides) => View::new_styled_with_style_and_overrides(context.clone(), class_name, ids,
                parser.as_deref_mut(), source_layout_id, style, overrides)?,
            None => View::new_styled_with_style(context.clone(), class_name, ids,
                parser.as_deref_mut(), source_layout_id, style)?,
        };
        let padding_flag = if view.padding().iter().any(|value| *value != 0) { 0x20 } else { 0 };
        let children = super::child_array::ChildSlots::new(Vec::new());
        let transition_listener:Arc<dyn crate::native_view::LayoutTransitionListener>=Arc::new(super::layout_transition::GroupListener{
            parent:Arc::downgrade(&view)});
        let group = Arc::new_cyclic(|self_reference| Self { storage: std::mem::ManuallyDrop::new(ViewGroupData { self_reference: self_reference.clone(),
            view, transition_listener, fields: Mutex::new(Fields {
            flags: padding_flag,
            children, children_count: 0,
            pre_sorted_children: None, child_transformation: None,
            persistent_drawing_cache: 0, cache_paint: None, layout_mode: -1,
            transition: None, hierarchy_listener: None, transitioning_views: None,
            transient_indices: None, current_drag_start_event: None,
            focused: None, default_focus: None, focused_in_cluster: None,
            first_touch_target: None, hover_targets: Vec::new(), hovered_self: false,
            tooltip_hover_target: None, tooltip_hovered_self: false, nested_scroll_axes:0,
            layout_called_while_suppressed: false, suppress_layout: false, children_interested_in_drag: None,
            layout_animation_controller: None,
            is_interested_in_drag: false, disappearing_children: None,
            child_unhandled_key_listeners: 0,
            child_count_with_transient_state: 0,
            last_touch_down_index: -1,last_touch_down_time:0,last_touch_down_point:[0.;2], insets_animation_dispatch_mode: 1 }) }), });
        let allocation: Arc<dyn ViewObject> = group.clone();
        group.view.bind_allocation(&allocation);
        let children = group.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).children.clone();
        group.publish_child_array(children)?;
        // isShowingLayoutBounds only uses DEBUG_DRAW with non-null AttachInfo; the
        // actual new ViewGroup has no AttachInfo, not an invented null attached root.
        group.view.set_flags(0x80, 0x80)?;
        group.fields.lock().unwrap_or_else(|e| e.into_inner()).flags |=
            1 | 2 | 0x10 | 0x40 | 0x4000;
        if context.application_target_sdk()? >= 11 { group.set_boolean_flag(0x200000, true); }
        group.set_descendant_focusability(0x20000)?;
        {
            let mut fields = group.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.children_count = 0;
            fields.persistent_drawing_cache = 2;
        }
        group.publish_child_array(super::child_array::ChildSlots::new(vec![None; 12]))?;
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = match parser {
            Some(parser) => theme.obtain_styled_attributes_xml_classified(parser, &r::VIEWGROUP, style[0], style[1]),
            None => theme.obtain_styled_attributes_null_classified(&r::VIEWGROUP, style[0], style[1]),
        }?;
        group.view.save_attribute_data_for_styleable()?;
        let count = attributes.get_index_count()?;
        for at in 0..count {
            let index = attributes.get_index(at)?;
            match index {
                r::VIEWGROUP_CLIPCHILDREN => {
                    let value = attributes.get_boolean_classified(index, true)?;
                    if group.boolean_flag(1) != value {
                        group.set_boolean_flag(1, value);
                        // The initialized child array really has count zero here.
                        // Later addView writers must pair RenderNode.setClipToBounds.
                        group.view.invalidate_detached(true, true)?;
                    }
                }
                r::VIEWGROUP_CLIPTOPADDING => {
                    let value = attributes.get_boolean_classified(index, true)?;
                    if group.boolean_flag(2) != value {
                        group.set_boolean_flag(2, value);
                        group.view.invalidate_detached(true, true)?;
                    }
                }
                r::VIEWGROUP_ANIMATIONCACHE =>
                    group.set_boolean_flag(0x40, attributes.get_boolean_classified(index, true)?),
                r::VIEWGROUP_PERSISTENTDRAWINGCACHE => group.fields.lock()
                    .unwrap_or_else(|e| e.into_inner()).persistent_drawing_cache =
                    attributes.get_int(index, 2)? & 3,
                r::VIEWGROUP_ADDSTATESFROMCHILDREN => {
                    group.set_boolean_flag(0x2000, attributes.get_boolean_classified(index, false)?);
                    group.refresh_constructor_drawable_state()?;
                }
                r::VIEWGROUP_ALWAYSDRAWNWITHCACHE =>
                    group.set_boolean_flag(0x4000, attributes.get_boolean_classified(index, true)?),
                r::VIEWGROUP_LAYOUTANIMATION => {
                    if attributes.get_resource_id(index, -1)
                        .map_err(construction::legacy_read_failure)? > 0 {
                        return Err(construction::unpaired("ViewGroup selected LayoutAnimation"));
                    }
                }
                r::VIEWGROUP_DESCENDANTFOCUSABILITY => {
                    let choice = attributes.get_int(index, 0)?;
                    let focusability = match choice { 0 => 0x20000, 1 => 0x40000, 2 => 0x60000,
                        _ => return Err(construction::unpaired("ViewGroup focusability array-index exception")) };
                    group.set_descendant_focusability(focusability)?;
                }
                r::VIEWGROUP_SPLITMOTIONEVENTS =>
                    group.set_boolean_flag(0x200000, attributes.get_boolean_classified(index, false)?),
                r::VIEWGROUP_ANIMATELAYOUTCHANGES => {
                    if attributes.get_boolean_classified(index, false)? {
                        group.set_layout_transition(Some(crate::native_layout_transition::LayoutTransition::new()?))?;
                    }
                }
                r::VIEWGROUP_LAYOUTMODE => {
                    let layout_mode = attributes.get_int(index, -1)?;
                    let changed = {
                        let mut fields = group.fields.lock().unwrap_or_else(|e| e.into_inner());
                        if fields.layout_mode == layout_mode { false }
                        else {
                            // Initial inherited mode is undefined and no children exist:
                            // invalidateInheritedLayoutMode's original first guard returns.
                            fields.layout_mode = layout_mode;
                            fields.flags = if layout_mode == -1 { fields.flags & !0x800000 }
                                else { fields.flags | 0x800000 };
                            true
                        }
                    };
                    if changed { group.view.request_layout()?; }
                }
                r::VIEWGROUP_TRANSITIONGROUP => {
                    group.set_boolean_flag(0x2000000, true);
                    group.set_boolean_flag(0x1000000, attributes.get_boolean_classified(index, false)?);
                }
                r::VIEWGROUP_TOUCHSCREENBLOCKSFOCUS =>
                    group.set_boolean_flag(0x4000000, attributes.get_boolean_classified(index, false)?),
                _ => {}, // Original switch has no default side effect.
            }
        }
        attributes.recycle_classified()?;
        Ok(group)
    }

    /// Inherited View object; this is not a copy or a second hierarchy node.
    pub fn view(&self) -> &Arc<View> { &self.view }

    pub(super) fn child_array(&self) -> (ChildArray, usize) {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (fields.children.clone(), fields.children_count)
    }
    /// Live mChildren lease and count, as held by an original child iteration;
    /// stores during it accept their new children against this live array.
    pub fn rooted_child_array(&self)
        -> Result<(super::child_array::ChildArrayLease, usize), CallbackFailure> {
        self.rooted_child_array_in_read(None)
    }
    pub(super) fn rooted_child_array_in_read(&self, source: Option<&super::ViewReadSource>)
        -> Result<(super::child_array::ChildArrayLease, usize), CallbackFailure> {
        if source.map_or(false, |source| !Arc::ptr_eq(&source.receiver.view, &self.view)) {
            return Err(construction::unpaired("child-array receiver is a different ViewGroup"));
        }
        // Original mChildren/count read. Retain that exact array after unlocking;
        // its own existing lease follows late stores without expanding this
        // receiver's Context, listeners, siblings or other unrelated fields.
        let (array, count) = self.child_array();
        let captured = array.rooted()?;
        Ok((captured, count))
    }

    fn publish_child_array(&self, array: ChildArray) -> Result<(), CallbackFailure> {
        let old = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).children, array);
        drop(old);
        Ok(())
    }

    /// Reads this same ViewGroup's live original child count.
    pub fn child_count(&self) -> usize {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).children_count
    }

    pub(crate) unsafe fn set_children_drawing_cache_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        let persistent_all_caches = self.persistent_drawing_cache() & 3 == 3;
        if enabled || !persistent_all_caches {
            let (children, count) = self.rooted_child_array_in_read(None)?;
            for index in 0..count {
                children.with_child_in_read(index, |child, _| child.inherited_view().set_drawing_cache_enabled(enabled))?;
            }
        }
        Ok(())
    }

    pub(crate) fn persistent_drawing_cache(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).persistent_drawing_cache
    }

    pub(crate) fn set_children_drawn_with_cache(&self, enabled: bool) { self.set_boolean_flag(0x8000, enabled); }

    pub(crate) fn always_drawn_with_cache(&self) -> bool { self.boolean_flag(0x4000) }

    /// Original ViewGroup.canAnimate reads the layout-animation controller.
    pub(crate) fn can_animate_super(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .layout_animation_controller.is_some()
    }

    /// Original live getChildAt receiver scoped through its actual consumer.
    /// The current count/array are read anew on each call; an out-of-range
    /// index is still null before any source acquisition. Select the actual
    /// child in that same read, before acquiring any source: acquisition can
    /// reenter and replace/remove the slot. This getter does not admit or hold
    /// an independent old child array; captured-array loops use their own lease.
    pub fn with_child_at<R>(&self, index: usize,
        call: impl FnOnce(Option<&Arc<dyn ViewObject>>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        self.with_child_at_rooted(index, |child, _source| call(child))
    }

    /// Same live getter and its already-completed independent child admission.
    /// The SDK return clones this actual outward root rather than admitting the
    /// same child a second time. No enclosing source or ancestry is substituted.
    pub(crate) fn with_child_at_rooted<R>(&self, index: usize,
        call: impl FnOnce(Option<&Arc<dyn ViewObject>>, Option<&super::ViewReference>)
            -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        let Some((child, prior)) = self.capture_child_at(index) else { return call(None, None); };
        let mut prior = Some(prior);
        let mut source = None;
        let result: Result<R, CallbackFailure> = (|| {
            if let Some(child) = child.as_ref() {
                source = match prior.as_ref().and_then(|prior| prior.child(index)) {
                    Some(source) => Some(source),
                    None => Some(super::ViewBinding::from_allocation(child).rooted()?),
                };
            }
            // Prior admitted sources bridge only the selected target's admission.
            // Successful admission owns that target independently; do not keep
            // unrelated old siblings alive through the Android child callback.
            drop(prior.take());
            call(child.as_ref(), source.as_ref())
        })();
        match result {
            Ok(value) => {
                drop(child);
                drop(source);
                Ok(value)
            },
            Err(error) => Err(error),
        }
    }

    /// Current and disappearing children for the opt-in leak report; no source is acquired.
    pub(in crate::native_view) fn diag_children(&self) -> Vec<Arc<dyn ViewObject>> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut children: Vec<Arc<dyn ViewObject>> = {
            let values = fields.children.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (0..fields.children_count).filter_map(|index| values[index].clone()).collect()
        };
        if let Some(disappearing) = &fields.disappearing_children { children.extend(disappearing.iter().cloned()); }
        children
    }

    // Capture the SAME live slot and its old array sources under the original
    // short read, before admission or APP code can replace/remove that slot.
    fn capture_child_at(&self, index: usize)
        -> Option<(Option<Arc<dyn ViewObject>>, super::child_array::ChildSnapshot)> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if index >= fields.children_count { return None; }
        let values = fields.children.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Some((values[index].clone(), values.snapshot()))
    }

    /// Same live getChildAt for a synchronous MAIN consumer. Reuse the actual
    /// selected child's physical admission and its old-slot/error protection;
    /// a parent-field graph is not an additional qualification for this read.
    /// # Safety
    /// receiver names this exact ViewGroup on its original UI owner. Escaping
    /// consumers must retain their own child reference, as with ordinary reads.
    pub(super) unsafe fn with_child_at_loan<R>(&self, index: usize,
        receiver: &super::ViewReadSource,
        call: impl FnOnce(Option<&super::ViewReadSource>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        if !Arc::ptr_eq(&receiver.receiver.view, &self.view) {
            return Err(construction::unpaired("child receiver is a different ViewGroup"));
        }
        self.with_child_at_rooted(index, |_child, source| match source {
            Some(source) => source.with_read(|read| call(Some(read.receiver))),
            None => call(None),
        })
    }

    /// Original live getChildAt for the selected native measurement bodies.
    /// The opaque callback argument cannot be mistaken for an independent
    /// ViewReference; an actual API/field acceptance explicitly calls rooted.
    /// # Safety
    /// Original UI owner; source is this same actual receiver and the closure
    /// keeps all child access synchronous. The existing loan's owned error
    /// tuple, old slot/pair and MAIN fence remain responsible through RETURN.
    pub unsafe fn with_measure_child<R>(&self, index: usize,
        source: Option<&super::ViewReadLoan<'_>>,
        call: impl FnOnce(Option<&super::ViewReadLoan<'_>>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        match source {
            Some(source) => self.with_child_at_loan(index, source.receiver, |child| {
                let loan = child.map(super::ViewReadLoan::new);
                call(loan.as_ref())
            }),
            None => self.with_child_at_rooted(index, |_child, source| {
                match source {
                    Some(source) => source.with_read(|read| call(Some(read))),
                    None => call(None),
                }
            }),
        }
    }

    pub(super) unsafe fn update_local_system_ui_visibility_super(&self, value: i32, changes: i32)
        -> Result<bool, CallbackFailure> {
        let mut changed = self.view.update_local_system_ui_visibility_super(value, changes)?;
        // Capture count/array only after the super call, but reread each slot
        // from that same array after earlier reentrant child callbacks.
        let (children, count) = self.rooted_child_array()?;
        for index in 0..count {
            changed |= children.with_child(index, |child| child.update_local_system_ui_visibility(value, changes))?;
        }
        Ok(changed)
    }

    pub(super) unsafe fn dispatch_system_ui_visibility_changed_super(&self, visibility: i32, read: &super::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        self.view.dispatch_system_ui_visibility_changed_super(visibility)?;
        let (children, count) = self.rooted_child_array_in_read(Some(read.receiver))?;
        for index in 0..count {
            children.with_child_in_read(index, |child, source| child.dispatch_system_ui_visibility_changed(visibility,
                &super::ViewReadLoan::new(source.ok_or_else(|| construction::unpaired("system UI child lacks selected read"))?)))?;
        }
        Ok(())
    }

    unsafe fn collect_view_and_child_attributes(&self,
        attach: &super::AttachInfo, visibility: i32, read: &super::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if visibility & 0x0c != 0 { return Ok(()); }
        self.view.perform_collect_view_attributes(attach, visibility);
        let (children, count) = self.rooted_child_array_in_read(Some(read.receiver))?;
        for index in 0..count {
            children.with_child_in_read(index, |child, source| {
                let child_visibility = child.inherited_view().visibility();
                dispatch_collect_view_attributes(child.as_ref(), attach, visibility | child_visibility,
                    &super::ViewReadLoan::new(source.ok_or_else(|| construction::unpaired("attribute child lacks selected read"))?))
            })?;
        }
        Ok(())
    }

    pub(super) unsafe fn dispatch_window_system_ui_visibility_changed_children(&self, visible: i32, read: &super::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        // Super's actual subclass callback has completed before the array/count
        // capture. The captured array's elements remain live between callbacks.
        let (children, count) = self.rooted_child_array_in_read(Some(read.receiver))?;
        for index in 0..count {
            children.with_child_in_read(index, |child, source| child.dispatch_window_system_ui_visibility_changed(visible,
                &super::ViewReadLoan::new(source.ok_or_else(|| construction::unpaired("window UI child lacks selected read"))?)))?;
        }
        Ok(())
    }

    pub(super) unsafe fn dispatch_configuration_changed_children(&self,
        configuration: Option<&crate::native_configuration::ConfigurationReference>)
        -> Result<(), CallbackFailure> {
        let (children, count) = self.rooted_child_array()?;
        for index in 0..count {
            children.with_child(index, |child| child.dispatch_configuration_changed(configuration))?;
        }
        Ok(())
    }

    pub(super) unsafe fn dispatch_screen_state_changed_children(&self, screen_state: i32)
        -> Result<(), CallbackFailure> {
        // super's virtual callback already returned. Reentrant insertion may
        // replace mChildren later; this loop retains the array selected here,
        // reading each of its live slots only when its turn is reached.
        let (children, count) = self.rooted_child_array()?;
        for index in 0..count {
            children.with_child(index, |child| child.dispatch_screen_state_changed(screen_state))?;
        }
        Ok(())
    }

    pub(super) unsafe fn dispatch_moved_to_display_children(&self,
        display: Option<&native_display_client::Display>,
        configuration: Option<&crate::native_configuration::ConfigurationReference>)
        -> Result<(), CallbackFailure> {
        let (children, count) = self.rooted_child_array()?;
        for index in 0..count {
            children.with_child(index, |child| child.dispatch_moved_to_display(display, configuration))?;
        }
        Ok(())
    }

    /// Original concrete class generateLayoutParams dispatch, using this same
    /// allocation rather than the inherited plain ViewGroup class.
    /// # Safety
    /// The same Context/component and XML cursor remain on the inflater owner.
    pub unsafe fn generate_layout_params(&self, parser: &mut native_system_resources_client::XmlResourceParser)
        -> Result<Arc<dyn super::LayoutParamsObject>, CallbackFailure> {
        let allocation = self.allocation()?;
        allocation.group_layout().expect("actual group allocation retains group methods")
            .generate_layout_params(parser)
    }

    /// Original addInArray only; attachViewToParent deliberately bypasses
    /// addView's transition/requestLayout/attach callbacks.
    unsafe fn add_in_array(&self,child:&Arc<dyn ViewObject>,index:i32)->Result<(),CallbackFailure>{
        loop {
            let (array, count) = self.child_array();
            let at = index as usize;
            if at > count {
                return Err(native_throwable_sdk::index_out_of_bounds_message(Some(
                    &format!("index={index} count={count}").to_utf16_vec())));
            }
            let replacement = {
                let children = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if children.len() == count {
                    let mut expanded = children.clone();
                    expanded.resize_with(children.len() + 12, || None);
                    Some((expanded, children.revision(), children.snapshot()))
                } else { None }
            };
            if let Some((replacement, array_revision, prior)) = replacement {
                let replacement = super::child_array::ChildSlots::new(replacement);
                let retired = {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let children = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if !Arc::ptr_eq(&fields.children, &array) || fields.children_count != count
                        || children.revision() != array_revision {
                        continue;
                    }
                    // In-array stores have their OWN revision even when the
                    // parent member stays unchanged.
                    let old = std::mem::replace(&mut fields.children, replacement.clone());
                    drop(children);
                    old
                };
                drop(retired);
                drop(replacement);
                drop(prior);
                continue;
            }
            let (revision, mut proposed) = {
                let children = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (children.revision(), children.clone())
            };
            for previous in (at..count).rev() {
                proposed[previous + 1] = proposed[previous].clone();
            }
            proposed[at] = Some(child.clone());
            let prepared = array.prepare(revision, proposed)?;
            let retired = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if !Arc::ptr_eq(&fields.children, &array) || fields.children_count != count { continue; }
                let mut children = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if !children.matches(&prepared) { continue; }
                if at < count && fields.last_touch_down_index >= index { fields.last_touch_down_index += 1; }
                fields.children_count += 1;
                children.publish(prepared)
            };
            drop(retired);
            break;
        }
        Ok(())
    }

    /// Original same-array parent/count/shift stores, without window detach.
    unsafe fn remove_from_array(&self,index:usize)->Result<(),CallbackFailure>{
        // removeFromArray reads the CURRENT array after the callbacks above,
        // but keeps that selected array through its parent/count/shift stores.
        let (children,_prior)={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let prior=fields.children.lock().unwrap_or_else(std::sync::PoisonError::into_inner).snapshot();
            (fields.children.clone(),prior)};
        let selected={let values=children.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            values.get(index).cloned().ok_or_else(||native_throwable_sdk::array_index_out_of_bounds(index as i32))?};
        let selected=selected.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !self.is_view_transitioning(&selected.inherited_view()){
            selected.inherited_view().replace_parent_field(None)?;
        }
        loop{
            let (count,revision,mut next)={
                let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let values=children.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.children_count,values.revision(),values.clone())
            };
            if index>=count{return Err(native_throwable_sdk::index_out_of_bounds_message(None));}
            for cursor in index..count-1{next[cursor]=next[cursor+1].clone();}
            next[count-1]=None;
            let pending=children.prepare(revision,next)?;
            let retired={
                let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut values=children.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if fields.children_count!=count{continue;}
                if !values.matches(&pending){continue;}
                fields.children_count=count-1;
                match fields.last_touch_down_index.cmp(&(index as i32)){
                    std::cmp::Ordering::Equal=>{
                        fields.last_touch_down_time=0;fields.last_touch_down_index= -1;
                    },
                    std::cmp::Ordering::Greater=>{
                        fields.last_touch_down_index=fields.last_touch_down_index.wrapping_sub(1);
                    },
                    std::cmp::Ordering::Less=>{},
                }
                values.publish(pending)
            };
            drop(retired);break;
        }
        Ok(())
    }

    fn allocation(&self) -> Result<Arc<dyn ViewObject>, CallbackFailure> {
        self.view.allocation.lock().unwrap_or_else(|error| error.into_inner())
            .as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| CallbackFailure::new(super::ReleasedViewAllocation))
    }

    /// Original removeAllViews suffix follows removeAllViewsInLayout, even when
    /// the real child count was zero. It is not a raw vector-clear substitute.
    /// # Safety
    /// Synchronous child/Context callbacks execute on the same hierarchy owner.
    pub unsafe fn remove_all_views(&self, source:Option<&super::ViewReference>) -> Result<(), CallbackFailure> {
        self.remove_all_views_in_layout(source)?;
        self.view.request_layout()?;
        self.view.invalidate()
    }

    /// Original removeView -> indexOfChild -> removeViewInternal -> original
    /// requestLayout/invalidate suffix. Identity is the same child allocation.
    /// # Safety
    /// Original serialized hierarchy owner and complete parent/child sources.
    pub unsafe fn remove_view(&self,child:Option<Arc<dyn ViewObject>>,source:Option<&super::ViewReference>,
        child_source:Option<&super::ViewReference>)->Result<(),CallbackFailure>{
        if self.remove_view_in_layout(child, source, child_source)? {
            self.view.request_layout()?;
            self.view.invalidate()?;
        }
        Ok(())
    }

    /// Original removeViewInLayout omits the outer layout and invalidation.
    /// # Safety
    /// Caller owns the original hierarchy and both supplied sources.
    pub(crate) unsafe fn remove_view_in_layout(&self, child: Option<Arc<dyn ViewObject>>,
        source: Option<&super::ViewReference>, child_source: Option<&super::ViewReference>)
        -> Result<bool, CallbackFailure> {
        let index={
            let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let children=fields.children.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            children.iter().take(fields.children_count).position(|value|match(value,&child){
                (None,None)=>true,(Some(a),Some(b))=>Arc::ptr_eq(&a.inherited_view(),&b.inherited_view()),_=>false})
        };
        let Some(index)=index else{return Ok(false);};
        let child=child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.remove_view_internal(index,child,source,child_source)?;
        Ok(true)
    }
    unsafe fn remove_view_internal(&self,index:usize,child:Arc<dyn ViewObject>,source:Option<&super::ViewReference>,
        child_source:Option<&super::ViewReference>)->Result<(),CallbackFailure>{
        let view=child.inherited_view();
        if let Some(transition)=self.layout_transition(){
            transition.remove_child(&self.view.reference()?,&view.reference()?,true)?;
        }
        let clear_child_focus = self.is_focused_child(&view);
        if clear_child_focus { child.unfocus(None)?; }
        self.clear_focused_in_cluster_if_child(&view)?;
        view.clear_accessibility_focus()?;
        self.cancel_touch_target(&child)?;
        unsafe { self.cancel_hover_target(&view)? };
        if view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_animation.is_some()
            ||self.is_view_transitioning(&view){
            return Err(construction::unpaired("ViewGroup.removeView addDisappearingView"));
        }else if view.attach_info().is_some(){view.reference()?.with_read(|read|child.dispatch_detached_from_window(read))?;}
        if child.has_transient_state(){
            view.with_physical_receiver(|child|
                <Self as super::ViewParent>::child_has_transient_state_changed(self, child, false))?;
        }
        self.view.need_global_attributes_update(false);
        self.remove_from_array(index)?;
        let has_unhandled=view.has_unhandled_key_listener()||child.inherited_group().map_or(false,|group|
            group.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).child_unhandled_key_listeners>0);
        if has_unhandled{return Err(construction::unpaired("ViewGroup.removeView decrementChildUnhandledKeyListeners"));}
        self.clear_default_focus_if_child(&view)?;
        if clear_child_focus {
            self.clear_child_focus_super()?;
            if !self.view.root_view_request_focus()? {
                self.view.notify_global_focus_cleared(&self.view.reference()?)?;
            }
        }
        self.allocation()?.group_layout().expect("same ViewGroup methods").on_view_removed(&child,source,child_source)?;
        self.notify_hierarchy_listener(&child,false,source,child_source)?;
        if view.visibility()!=8{self.notify_subtree_accessibility_state_changed()?;}
        {
            let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(indices)=fields.transient_indices.as_mut(){for value in indices{
                if (index as i32)<*value{*value=value.wrapping_sub(1);}
            }}
            if fields.current_drag_start_event.is_some(){drop(fields);
                return Err(construction::unpaired("ViewGroup.removeView childrenInterestedInDrag"));}
        }
        Ok(())
    }

    /// Original same-array identity comparison; no equals callback is called.
    pub fn index_of_child(&self,child:&Arc<dyn ViewObject>)->i32{
        let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let children=fields.children.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        children.iter().take(fields.children_count).position(|candidate|candidate.as_ref().map_or(false,
            |candidate|Arc::ptr_eq(&candidate.inherited_view(),&child.inherited_view())))
            .map_or(-1,|index|index as i32)
    }

    /// Brings the same child to the end of its existing ViewGroup without a detach/attach.
    /// # Safety
    /// Call on this hierarchy's owner with the actual Group and child sources rooted.
    pub unsafe fn bring_child_to_front(&self, child: &Arc<dyn ViewObject>) -> Result<(), CallbackFailure> {
        let view = child.inherited_view();
        loop {
            let (array, count) = self.child_array();
            let (revision, mut children, index) = {
                let values = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let index = values.iter().take(count).position(|entry| entry.as_ref().is_some_and(|entry|
                    Arc::ptr_eq(&entry.inherited_view(), &view)));
                let Some(index) = index else { return Ok(()); };
                (values.revision(), values.clone(), index)
            };
            children[index..count].rotate_left(1);
            let prepared = array.prepare(revision, children)?;
            let retired = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut entries = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if !Arc::ptr_eq(&fields.children, &array) || fields.children_count != count
                    || !entries.matches(&prepared) { continue; }
                match fields.last_touch_down_index.cmp(&(index as i32)) {
                    std::cmp::Ordering::Equal => {
                        fields.last_touch_down_index = -1;
                        fields.last_touch_down_time = 0;
                    }
                    std::cmp::Ordering::Greater => fields.last_touch_down_index -= 1,
                    std::cmp::Ordering::Less => {}
                }
                entries.publish(prepared)
            };
            drop(retired);
            self.view.request_layout()?;
            return self.view.invalidate();
        }
    }
    /// Original removeViewAt keeps the selected index even when callbacks mutate
    /// children. It does not call removeView and redo indexOfChild afterwards.
    /// # Safety
    /// Run on the original serialized hierarchy owner, retaining the complete
    /// parent/child allocations and field/code sources through callbacks and
    /// failure readout. No caller field guard may span those callbacks.
    pub unsafe fn remove_view_at(&self,index:i32,source:Option<&super::ViewReference>)->Result<(),CallbackFailure>{
        self.with_child_at_rooted(index as usize,|child,child_source|{
            let child=child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.remove_view_internal(index as usize,child.clone(),source,child_source)
        })?;
        self.view.request_layout()?;self.view.invalidate()
    }
    /// Original temporary detach: setDetached first, then only removeFromArray.
    /// No dispatchDetachedFromWindow/onViewRemoved/requestLayout is added.
    /// # Safety
    /// Use the original serialized hierarchy owner and retain the complete
    /// parent/selected child and their field/code sources through removal.
    pub unsafe fn detach_view_from_parent(&self,index:i32)->Result<(),CallbackFailure>{
        if index>=0&&(index as usize)<self.child_count(){
            self.with_child_at(index as usize,|child|{
                let child=child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                child.inherited_view().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .private_flags4|=0x2000;Ok(())
            })?;
        }
        self.remove_from_array(index as usize)
    }

    /// Original detachViewsFromParent keeps the remaining rows in a single
    /// array update and leaves the rows' window attachment in place.
    ///
    /// # Safety
    /// The original hierarchy owner retains the children through final detach
    /// or reattachment. The range is selected on that same owner.
    pub(crate) unsafe fn detach_views_from_parent(
        &self,
        start: usize,
        count: usize,
    ) -> Result<(), CallbackFailure> {
        let (rooted, child_count) = self.rooted_child_array_in_read(None)?;
        let end = start.saturating_add(count).min(child_count);
        if start >= end {
            return Ok(());
        }
        for index in start..end {
            rooted.with_child_in_read(index, |child, _| {
                let view = child.inherited_view();
                view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .private_flags4 |= 0x2000;
                view.replace_parent_field(None)
            })?;
        }
        let children = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .children.clone();
        let (revision, mut next) = {
            let values = children.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (values.revision(), values.clone())
        };
        let remaining = child_count - (end - start);
        for index in start..remaining {
            next[index] = next[index + end - start].clone();
        }
        for index in remaining..child_count {
            next[index] = None;
        }
        let pending = children.prepare(revision, next)?;
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut values = children.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.children_count != child_count || !values.matches(&pending) {
                return Err(construction::unpaired("ViewGroup child range changed during detach"));
            }
            fields.children_count = remaining;
            values.publish(pending)
        };
        drop(retired);
        Ok(())
    }
    /// Original detachAllViewsFromParent. Existing window attachment and
    /// callbacks belong to the eventual reattach or final removal.
    ///
    /// # Safety
    /// Same hierarchy caller, with the original ViewGroup and its row leases live.
    pub(crate) unsafe fn detach_all_views_from_parent(&self) -> Result<(), CallbackFailure> {
        let (children, count) = self.rooted_child_array_in_read(None)?;
        if count == 0 { return Ok(()); }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).children_count = 0;
        for index in (0..count).rev() {
            children.with_child_in_read(index, |child, _| {
                let view = child.inherited_view();
                view.replace_parent_field(None)?;
                view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags4 |= 0x2000;
                children.set(index, None)
            })?;
        }
        Ok(())
    }
    /// Original temporary reattachment, not addView or dispatchAttachedToWindow.
    /// # Safety
    /// Use the original serialized hierarchy owner with the same detached child
    /// and params. Keep their complete allocations and field/code sources alive
    /// through virtual calls, failure readout and release, without field guards.
    pub unsafe fn attach_view_to_parent(&self,child:Arc<dyn ViewObject>,mut index:i32,
        params:Arc<dyn super::LayoutParamsObject>)->Result<(),CallbackFailure>{
        let view=child.inherited_view();
        view.replace_layout_params_field(Some(super::ViewLayoutParamsReference::Group(params)))?;
        if index<0{index=self.child_count() as i32;}
        self.add_in_array(&child,index)?;
        let parent:Arc<dyn super::ViewParent>=self.self_reference.upgrade()
            .ok_or_else(||CallbackFailure::new(super::ReleasedViewAllocation))?;
        view.replace_parent_field(Some(&parent))?;
        {let mut fields=view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.private_flags=(fields.private_flags&!0x00200000&!0x8000)|0x20|i32::MIN;
            fields.private_flags4&=!0x2000;}
        self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags|=i32::MIN;
        if child.has_focus() {
            let child = view.reference()?;
            let focused = child.find_focus()?;
            super::ViewParent::request_child_focus(self, &child, focused.as_ref())?;
        }
        let visible=self.view.is_attached_to_window()&&self.view.window_visibility()?==0&&self.view.is_shown()?;
        self.allocation()?.dispatch_visibility_aggregated(visible, None)?;
        self.notify_subtree_accessibility_state_changed()
    }
    /// Original final removal of an already temporarily detached child. This
    /// does not change the child array again or invent a parent/attach callback.
    /// # Safety
    /// Use the original serialized hierarchy owner and the same detached child,
    /// retaining complete allocations and field/code sources through transition,
    /// detach and hierarchy callbacks and their failure release.
    pub unsafe fn remove_detached_view(&self,child:Arc<dyn ViewObject>,animate:bool,source:Option<&super::ViewReference>,
        child_source:Option<&super::ViewReference>)->Result<(),CallbackFailure>{
        let view=child.inherited_view();
        if let Some(transition)=self.layout_transition(){
            transition.remove_child(&self.view.reference()?,&view.reference()?,true)?;
        }
        if self.is_focused_child(&view) { child.clear_focus()?; }
        self.clear_default_focus_if_child(&view)?;
        self.clear_focused_in_cluster_if_child(&view)?;
        view.clear_accessibility_focus()?;
        self.cancel_touch_target(&child)?;
        unsafe { self.cancel_hover_target(&view)? };
        if (animate&&view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_animation.is_some())
            ||self.is_view_transitioning(&view){
            return Err(construction::unpaired("ViewGroup.removeDetachedView addDisappearingView"));
        }else if view.attach_info().is_some(){view.reference()?.with_read(|read|child.dispatch_detached_from_window(read))?;}
        if child.has_transient_state(){
            view.with_physical_receiver(|child|
                <Self as super::ViewParent>::child_has_transient_state_changed(self, child, false))?;
        }
        self.allocation()?.group_layout().expect("same ViewGroup methods").on_view_removed(&child,source,child_source)?;
        self.notify_hierarchy_listener(&child,false,source,child_source)?;
        Ok(())
    }

    /// Original public in-layout removal, retaining the same child array across
    /// detach, transition and parent callbacks.
    /// # Safety
    /// Invoke on the actual hierarchy owner with complete child sources.
    pub unsafe fn remove_all_views_in_layout(&self, receiver:Option<&super::ViewReference>) -> Result<(), CallbackFailure> {
        let (count, children, focused, prior) = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            let count = fields.children_count;
            if count == 0 { return Ok(()); }
            // Original count is cleared before any child/focus/transition callback.
            fields.children_count = 0;
            let prior = fields.children.lock().unwrap_or_else(std::sync::PoisonError::into_inner).snapshot();
            (count, fields.children.clone(), fields.focused.clone(), prior)
        };
        let sources = children.rooted()?;
        // Only the first acceptance needed that bridge. The same array lease
        // now owns its live slots, and each callback keeps its selected child.
        drop(prior);
        // Capture detach once, after count/focused publication, exactly like
        // removeAllViewsInLayout. Reentrant callbacks do not change this local.
        let detach = self.view.attach_info().is_some();
        let mut removed_focus = None;
        self.view.need_global_attributes_update(false);
        for index in (0..count).rev() {
            sources.with_child_in_read(index, |child, source| {
            if let Some(transition)=self.layout_transition(){transition.remove_child(&self.view.reference()?,
                &child.inherited_view().reference()?,true)?;}
            let view = child.inherited_view();
            if focused.as_ref().map_or(false, |focused|
                std::ptr::eq(Arc::as_ptr(focused).cast::<()>(), Arc::as_ptr(child).cast::<()>())) {
                let focus = view.reference()?;
                child.unfocus(None)?;
                removed_focus = Some(focus);
            }
            view.clear_accessibility_focus()?;
            self.cancel_touch_target(child)?;
            unsafe { self.cancel_hover_target(&view)? };
            if view.fields.lock().unwrap_or_else(|error| error.into_inner()).current_animation.is_some()
                || self.is_view_transitioning(view.as_ref()) {
                return Err(construction::unpaired("ViewGroup addDisappearingView"));
            } else if detach {
                child.dispatch_detached_from_window(&super::ViewReadLoan::new(source
                    .ok_or_else(|| construction::unpaired("old removal slot has no selected child source"))?))?;
            }
            if child.has_transient_state() {
                view.with_physical_receiver(|child|
                    <Self as super::ViewParent>::child_has_transient_state_changed(self, child, false))?;
            }
            let allocation = self.allocation()?;
            let child_source=source.and_then(|source|source.full.as_ref());
            allocation.group_layout().expect("original ViewGroup allocation methods").on_view_removed(child,receiver,child_source)?;
            self.notify_hierarchy_listener(child,false,receiver,child_source)?;
            view.replace_parent_field(None)?;
            sources.set(index, None)?;
            Ok(())
            })?;
        }
        let default = self.default_focus();
        if let Some(default) = default {
            self.clear_default_focus(&default.inherited_view())?;
        }
        let has_cluster_focus = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .focused_in_cluster.is_some();
        if has_cluster_focus {
            self.clear_focused_in_cluster()?;
        }
        if let Some(focused) = removed_focus {
            <Self as super::ViewParent>::clear_child_focus(self, &focused)?;
            if !self.view.root_view_request_focus()? {
                self.view.notify_global_focus_cleared(&focused)?;
            }
        }
        Ok(())
    }

    /// Original addView(View) -> addView(View,-1), including getLayoutParams
    /// and virtual generateDefaultLayoutParams before the three-argument body.
    /// # Safety
    /// Same original hierarchy owner and complete child/parent source roots.
    pub unsafe fn add_view_default(&self,child:Option<Arc<dyn ViewObject>>)->Result<(),CallbackFailure>{
        self.add_view_default_in_source(child, None, None)
    }
    /// Same overload with the SDK argument's actual already-admitted child.
    /// # Safety
    /// source, when present, is this exact child allocation on its MAIN owner;
    /// parent_source is this same group's actual complete receiver.
    pub(super) unsafe fn add_view_default_in_source(&self, child: Option<Arc<dyn ViewObject>>,
        source: Option<&super::ViewReference>, parent_source: Option<&super::ViewReference>) -> Result<(), CallbackFailure> {
        self.allocation()?.group_layout().expect("original ViewGroup class methods").check_add_view(self)?;
        self.add_view_at_in_source(child, -1, source, parent_source)
    }
    /// Original addView(View,index) overload: null guard, same child's current
    /// params, virtual default fallback, then the existing three-arg method.
    /// # Safety
    /// Same complete group/child and original serialized hierarchy owner.
    pub unsafe fn add_view_at(&self,child:Option<Arc<dyn ViewObject>>,index:i32)->Result<(),CallbackFailure>{
        self.add_view_at_in_source(child, index, None, None)
    }
    /// Same indexed overload, preserving its original parameter reads/virtuals.
    /// # Safety
    /// source is the same actual nullable child argument. parent_source is the
    /// same group receiver and stays held through its original callbacks/CF.
    pub(crate) unsafe fn add_view_at_in_source(&self, child: Option<Arc<dyn ViewObject>>,
        index: i32, source: Option<&super::ViewReference>, parent_source: Option<&super::ViewReference>) -> Result<(), CallbackFailure> {
        self.allocation()?.group_layout().expect("original ViewGroup class methods").check_add_view(self)?;
        let child=child.ok_or_else(||native_throwable_sdk::illegal_argument_message(Some(
            &"Cannot add a null child view to a ViewGroup".to_utf16_vec())))?;
        let params = match child.inherited_view().layout_params() {
            Some(params) => params,
            None => {
                let params = self.allocation()?.group_layout().expect("original ViewGroup class methods")
                    .default_layout_params()?.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
                        &"generateDefaultLayoutParams() cannot return null  ".to_utf16_vec())))?;
                ViewLayoutParamsReference::Group(params)
            }
        };
        self.add_view_with_params(Some(child), index, params, source, parent_source)
    }
    /// Same original group flags; only clip-to-padding changes invalidate.
    /// # Safety
    /// The original serialized hierarchy owner through invalidation callbacks.
    pub unsafe fn set_clip_to_padding(&self,value:bool)->Result<(),CallbackFailure>{
        if self.boolean_flag(2)!=value{self.set_boolean_flag(2,value);self.view.invalidate_detached(true,true)?;}
        Ok(())
    }
    /// The same padding and clip bits used by adapter-based fill.
    pub(crate) fn clips_children_to_padding(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags & 0x22 == 0x22
    }

    /// Original setClipChildren changes both the group flag and current RenderNodes.
    /// # Safety
    /// The actual hierarchy and serialized graphics owner stay live during the update.
    pub unsafe fn set_clip_children(&self, value: bool) -> Result<(), CallbackFailure> {
        if self.boolean_flag(1) == value { return Ok(()); }
        self.set_boolean_flag(1, value);
        let (children, count) = self.rooted_child_array()?;
        for index in 0..count {
            children.with_child(index, |child| {
                let view = child.inherited_view();
                let node = view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).render_node.clone();
                let node = node.ok_or_else(|| construction::unpaired("View constructor RenderNode"))?;
                node.set_clip_to_bounds(value);
                Ok(())
            })?;
        }
        self.view.invalidate_detached(true, true)
    }
    /// Sets the original legacy always-drawn-with-cache flag without redraw.
    pub fn set_always_drawn_with_cache_enabled(&self,value:bool){self.set_boolean_flag(0x4000,value);}
    /// Original assignment-only setter; changing mid-stream does not cancel it.
    pub fn set_motion_event_splitting_enabled(&self,value:bool){self.set_boolean_flag(0x200000,value);}

    /// Original addView(View,index,params), including actual late child attachment.
    /// Optional transition/listener fields retain their original read positions.
    /// # Safety
    /// View/Context methods and child callbacks run on their original owner.
    pub unsafe fn add_view(&self, child: Option<Arc<dyn ViewObject>>, index: i32,
        params: Arc<dyn super::LayoutParamsObject>) -> Result<(), CallbackFailure> {
        self.add_view_in_source(child, index, params, None, None)
    }
    /// Same original body. The actual parent source supports its synchronous
    /// AttachInfo read; the child source supports finite RTL recursion. Neither
    /// outward source is stored in the resident hierarchy.
    /// # Safety
    /// source is the exact child with full fields/context/code on MAIN.
    /// parent_source, when supplied, is this exact parent receiver. An internal
    /// caller without one keeps its original independent non-null attach read.
    /// The original null/dispatch-prevented branch requires no AttachInfo loan.
    pub unsafe fn add_view_in_source(&self, child: Option<Arc<dyn ViewObject>>, index: i32,
        params: Arc<dyn super::LayoutParamsObject>, source: Option<&super::ViewReference>,
        parent_source: Option<&super::ViewReference>) -> Result<(), CallbackFailure> {
        self.add_view_with_params(child, index, ViewLayoutParamsReference::Group(params), source, parent_source)
    }

    unsafe fn add_view_with_params(&self, child: Option<Arc<dyn ViewObject>>, index: i32,
        params: ViewLayoutParamsReference, source: Option<&ViewReference>,
        parent_source: Option<&ViewReference>) -> Result<(), CallbackFailure> {
        self.allocation()?.group_layout().expect("original ViewGroup class methods").check_add_view(self)?;
        let child = child.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"Cannot add a null child view to a ViewGroup".to_utf16_vec())))?;
        self.view.request_layout()?;
        self.view.invalidate()?;
        self.add_view_inner(child, index, params, false, source, parent_source)
    }

    /// Original protected addViewInLayout(..., true) for adapter-selected rows.
    ///
    /// # Safety
    /// The original parent and exact row remain live on the hierarchy owner.
    pub(crate) unsafe fn add_view_in_layout(&self, child: &super::ViewReference, index: i32,
        params: Arc<dyn super::LayoutParamsObject>, parent: Option<&super::ViewReference>)
        -> Result<(), CallbackFailure> {
        child.view().replace_parent_field(None)?;
        self.add_view_inner(child.allocation()?, index, ViewLayoutParamsReference::Group(params),
            true, Some(child), parent)?;
        let mut fields = child.view().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.private_flags = (fields.private_flags & !0x0020_0000) | 0x20;
        Ok(())
    }

    /// Original cleanupLayoutState used when a row retains its measured size.
    pub(crate) fn cleanup_layout_state(&self, child: &super::ViewReference) {
        child.view().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags &= !0x1000;
    }

    unsafe fn add_view_inner(&self, child: Arc<dyn ViewObject>, mut index: i32,
        params: ViewLayoutParamsReference, prevent_request_layout: bool,
        source: Option<&super::ViewReference>, parent_source: Option<&super::ViewReference>)
        -> Result<(), CallbackFailure> {
        if let Some(transition)=self.layout_transition(){transition.cancel_type(3)?;}
        let view = child.inherited_view();
        if view.parent()?.is_some() {
            return Err(native_throwable_sdk::illegal_state_message(Some(&
                "The specified child already has a parent. You must call removeView() on the child's parent first."
                    .to_utf16_vec())));
        }
        if let Some(transition)=self.layout_transition(){transition.add_child(&self.view.reference()?,&view.reference()?,true)?;}
        let allocation = self.allocation()?;
        let methods = allocation.group_layout().expect("original ViewGroup class methods");
        let params = match params {
            ViewLayoutParamsReference::Group(params) => {
                if methods.check_layout_params(&params)? { params }
                else { methods.copy_layout_params(&params)? }
            }
            window @ ViewLayoutParamsReference::Window(_) => {
                // APP declarations still use the SDK's group-only LayoutParams facet.
                if self.view.application_class().is_some() {
                    return Err(construction::unpaired("APP ViewGroup addView existing WindowManager.LayoutParams conversion"));
                }
                methods.copy_window_layout_params(window.size())?
            }
        };
        if prevent_request_layout {
            view.replace_layout_params_field(Some(super::ViewLayoutParamsReference::Group(params)))?;
        } else {
            view.set_layout_params(Some(params))?;
        }
        if index < 0 {
            index = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).children_count as i32;
        }
        self.add_in_array(&child,index)?;
        let parent: Arc<dyn super::ViewParent> = self.self_reference.upgrade()
            .expect("same live ViewGroup add caller");
        view.replace_parent_field(Some(&parent))?;
        let child_has_unhandled = view.has_unhandled_key_listener()
            || child.inherited_group().map_or(false, |group|
                group.fields.lock().unwrap_or_else(|error| error.into_inner()).child_unhandled_key_listeners > 0);
        if child_has_unhandled {
            return Err(construction::unpaired("ViewGroup incrementChildUnhandledKeyListeners parent propagation"));
        }
        if child.has_focus() {
            let child = view.reference()?;
            // A non-modal drop-down can report focus through hijackFocus
            // before it has an actual focused View in its hierarchy.
            let focused = child.find_focus()?;
            super::ViewParent::request_child_focus(self, &child, focused.as_ref())?;
        }
        // The original nullable mAttachInfo/flag test precedes attachment
        // work. A null field has no AttachInfo data to borrow: do not issue
        // another independent View merely to discover that original null.
        // Metadata admission below cannot invoke Android callbacks or change
        // this MAIN-owned field between this presence test and its paired read.
        let attach_receiver = if self.view.attach_info().is_some() && !self.boolean_flag(0x400000) {
            Some(match parent_source {
                Some(receiver) => self.view.completed_drawable_receiver(Some(receiver))
                    .expect("addView reads AttachInfo from its complete same parent receiver"),
                None => self.view.reference()?,
            })
        } else { None };
        let attach = attach_receiver.as_ref().map(super::ViewReference::attach_read).transpose()?.flatten();
        let mut attached_child_source = None;
        if let (Some(_attach_receiver), Some(attach)) = (attach_receiver.as_ref(), attach) {
            let last_keep_on = {
                let mut fields = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let previous = fields.keep_screen_on;
                fields.keep_screen_on = false;
                previous
            };
            // ai remains the original local, while the dispatch argument is a
            // fresh mAttachInfo read. No storage lock crosses the actual child
            // callback; a thrown failure deliberately leaves keepScreenOn as-is.
            let current = self.view.attach_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let visibility = self.view.visibility();
            let child_source = view.reference()?;
            child_source.with_read(|read| child.dispatch_attached_to_window(&current, visibility, read))?;
            let needs_global_update = attach.fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).keep_screen_on;
            if needs_global_update {
                self.view.need_global_attributes_update(true);
            }
            attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keep_screen_on = last_keep_on;
            // The callback may remove/replace this array slot. Its already
            // accepted actual child, not a later getChildAt, supports RTL.
            if source.is_none() { attached_child_source = Some(child_source); }
        }
        if view.is_layout_direction_inherited() {
            match source.or(attached_child_source.as_ref()) {
                Some(source) => source.reset_rtl_properties()?,
                None => match parent_source {
                    Some(parent) => {
                        // No attach callback ran on this branch. The original
                        // add/store and Parent publication still name THIS
                        // child at this exact index; select its actual support
                        // from the actual array's accepted child lease.
                        let parent = parent.local_read_source()?;
                        self.with_child_at_loan(index as usize, &parent, |selected| {
                            let selected = selected.ok_or_else(|| construction::unpaired(
                                "newly added RTL child lost its original slot"))?;
                            if !selected.receiver.same_allocation(&super::ViewBinding::from_allocation(&child)) {
                                return Err(construction::unpaired("newly added RTL slot names another child"));
                            }
                            view.reset_rtl_properties_in_read(Some(selected))
                        })?;
                    },
                    None => view.reset_rtl_properties()?,
                },
            }
        }
        let callback_child_source=source.or(attached_child_source.as_ref());
        allocation.group_layout().expect("same original ViewGroup methods").on_view_added(&child,parent_source,callback_child_source)?;
        // dispatchViewAdded invokes the actual nullable hierarchy listener AFTER
        // the concrete onViewAdded override and its committed effects.
        self.notify_hierarchy_listener(&child,true,parent_source,callback_child_source)?;
        drop(attached_child_source);
        if view.fields.lock().unwrap_or_else(|error| error.into_inner()).view_flags & 0x0040_0000 != 0 {
            self.set_boolean_flag(0x10000, true);
        }
        if view.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags2 & i32::MIN != 0 {
            return Err(construction::unpaired("ViewGroup childHasTransientStateChanged"));
        }
        let visibility = view.fields.lock().unwrap_or_else(|error| error.into_inner()).view_flags & 0x0c;
        if visibility != 8 { self.notify_subtree_accessibility_state_changed()?; }
        {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(indices) = fields.transient_indices.as_mut() {
                for value in indices { if index <= *value { *value += 1; } }
            }
        }
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).current_drag_start_event.is_some()
            && view.fields.lock().unwrap_or_else(|error| error.into_inner()).view_flags & 0x0c == 0 {
            return Err(construction::unpaired("ViewGroup notifyChildOfDragStart"));
        }
        if Self::child_has_default_focus(child.as_ref()) { self.set_default_focus(child.clone())?; }
        let context = self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if context.autofill_compatibility_enabled()? {
            let _provider = view.accessibility_node_provider();
        }
        Ok(())
    }

    unsafe fn notify_subtree_accessibility_state_changed(&self) -> Result<(), CallbackFailure> {
        self.view.notify_subtree_accessibility_state_changed()
    }

    pub(super) fn is_view_transitioning(&self, child: &super::View) -> bool {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).transitioning_views.as_ref()
            .map_or(false, |views| views.iter().any(|view| std::ptr::eq(view.inherited_view().as_ref(), child)))
    }

    /// Original bit-field setter with no child/parent callback and no external borrow.
    fn set_boolean_flag(&self, flag: i32, enabled: bool) {
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        if enabled { fields.flags |= flag; } else { fields.flags &= !flag; }
    }
    pub(super) fn boolean_flag(&self, flag: i32) -> bool {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).flags & flag != 0
    }

    pub(crate) fn is_showing_context_menu_with_coords(&self) -> bool {
        self.boolean_flag(FLAG_SHOW_CONTEXT_MENU_WITH_COORDS)
    }

    /// Run the legacy override before forwarding the coordinate overload to the parent.
    /// The original flag is cleared even if the override returns an Android exception.
    pub(crate) unsafe fn show_context_menu_for_child_super(
        &self, receiver: &dyn ViewObject, child: Option<&ViewReference>, point: Option<[f32; 2]>,
    ) -> Result<bool, CallbackFailure> {
        if point.is_some() {
            self.set_boolean_flag(FLAG_SHOW_CONTEXT_MENU_WITH_COORDS, true);
            let handled = unsafe { receiver.show_context_menu_for_child(child, None) };
            self.set_boolean_flag(FLAG_SHOW_CONTEXT_MENU_WITH_COORDS, false);
            if handled? {
                return Ok(true);
            }
        } else if self.is_showing_context_menu_with_coords() {
            return Ok(false);
        }
        match self.view.parent()? {
            Some(parent) => unsafe { parent.show_context_menu_for_child(child, point) },
            None => Ok(false),
        }
    }

    pub(super) fn update_padding_flag(&self) {
        self.set_boolean_flag(0x20, self.view.padding().iter().any(|value| *value != 0));
    }

    unsafe fn refresh_constructor_drawable_state(&self) -> Result<(), CallbackFailure> {
        self.view.reference()?.allocation()?.refresh_drawable_state()
    }

    /// Same original validation and field mask; not an inferred per-child focus mode.
    pub fn set_descendant_focusability(&self, focusability: i32) -> Result<(), CallbackFailure> {
        if !matches!(focusability, 0x20000 | 0x40000 | 0x60000) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"must be one of FOCUS_BEFORE_DESCENDANTS, FOCUS_AFTER_DESCENDANTS, FOCUS_BLOCK_DESCENDANTS"
                    .to_utf16_vec())));
        }
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.flags = (fields.flags & !0x60000) | (focusability & 0x60000);
        Ok(())
    }
}

/// Collects the window attributes of the same View and its visible descendants.
/// # Safety
/// The loan and receiver must refer to the same allocation on its hierarchy thread.
pub(crate) unsafe fn dispatch_collect_view_attributes(receiver: &dyn ViewObject,
    attach: &super::AttachInfo, visibility: i32, read: &super::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
    if let Some(group) = receiver.inherited_group() {
        return unsafe { group.collect_view_and_child_attributes(attach, visibility, read) };
    }
    receiver.inherited_view().perform_collect_view_attributes(attach, visibility);
    Ok(())
}

impl ViewGroup {
    /// Original ViewGroup key focus path, with each live flag read at its
    /// original point and no hierarchy storage loan across a child callback.
    /// # Safety
    /// Same UI hierarchy and independently retained complete child/receiver sources.
    #[inline(always)]
    pub unsafe fn dispatch_key_event_super<O: crate::native_view::ViewObject + ?Sized>(&self,
        receiver: &O, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.dispatch_key_event_super_shared(receiver.as_view_object(), event)
    }
    #[inline(never)]
    unsafe fn dispatch_key_event_super_shared(&self,
        receiver: &dyn ViewObject, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        // APP onKey* overrides only matter on the self-focused branch, whose View superclass
        // dispatch enforces the class declaration; focused-child routing reads no override.
        if crate::native_input_event_consistency_verifier::InputEventConsistencyVerifier::is_instrumentation_enabled()? {
            return Err(crate::native_view::construction::unpaired("ViewGroup key-event consistency verifier callbacks"));
        }
        let flags = self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags;
        if flags & (2 | 0x10) == (2 | 0x10) {
            if self.view.dispatch_key_event_super(receiver, event)? { return Ok(true); }
        } else if let Some(focused) = self.focused_child()? {
            let bounds = focused.view().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags & 0x10 != 0;
            if bounds {
                let result = focused.allocation()?.dispatch_key_event(event);
                if result? { return Ok(true); }
            }
        }
        Ok(false)
    }
    pub(crate) unsafe fn dispatch_key_shortcut_event_super(&self,
        receiver: &dyn ViewObject, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        let flags = self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags;
        if flags & (2 | 0x10) == (2 | 0x10) {
            return receiver.on_key_shortcut(event);
        }
        if let Some(child) = self.focused_child()? {
            let has_bounds = child.view().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .private_flags & 0x10 != 0;
            if has_bounds {
                return child.allocation()?.dispatch_key_shortcut_event(event);
            }
        }
        Ok(false)
    }
    pub(super) unsafe fn dispatch_drawable_hotspot_changed_super(&self, x: f32, y: f32) -> Result<(), CallbackFailure> {
        let (children, count) = self.rooted_child_array()?;
        for index in 0..count {
            children.with_child(index, |child| {
                let clickable = child.is_clickable()?;
                let view = child.inherited_view();
                let non_actionable = !clickable && !view.is_long_clickable();
                let duplicates = view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 0x00400000 != 0;
                if non_actionable || duplicates {
                    let mut point=[x,y];
                    self.transform_point_to_child(&mut point,&view)?;
                    child.drawable_hotspot_changed(point[0], point[1])?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}

impl ViewGroup {
    fn is_focused_child(&self, child: &Arc<View>) -> bool {
        let focused = self.fields.lock().unwrap_or_else(|error| error.into_inner()).focused.clone();
        focused.is_some_and(|focused| Arc::ptr_eq(&focused.inherited_view(), child))
    }

    fn default_focus(&self) -> Option<Arc<dyn ViewObject>> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).default_focus.clone()
    }

    fn child_has_default_focus(child: &dyn ViewObject) -> bool {
        child.inherited_view().is_focused_by_default()
            || child.inherited_group().is_some_and(|group| {
                group.fields.lock().unwrap_or_else(|error| error.into_inner()).default_focus.is_some()
            })
    }

    fn store_default_focus(&self, child: Option<Arc<dyn ViewObject>>) {
        let retired = std::mem::replace(
            &mut self.fields.lock().unwrap_or_else(|error| error.into_inner()).default_focus,
            child,
        );
        drop(retired);
    }

    pub(super) fn set_default_focus(&self, child: Arc<dyn ViewObject>) -> Result<(), CallbackFailure> {
        if self.default_focus().is_some_and(|current| current.inherited_view().is_focused_by_default()) {
            return Ok(());
        }
        self.store_default_focus(Some(child));
        if let Some(parent) = self.view.parent()?.and_then(|parent| parent.inherited_group()) {
            parent.set_default_focus(self.allocation()?)?;
        }
        Ok(())
    }

    fn clear_default_focus_if_child(&self, child: &View) -> Result<(), CallbackFailure> {
        if self.default_focus().is_some_and(|current| std::ptr::eq(current.inherited_view().as_ref(), child)) {
            self.clear_default_focus(child)?;
        }
        Ok(())
    }

    pub(super) fn clear_default_focus(&self, child: &View) -> Result<(), CallbackFailure> {
        if self.default_focus().is_some_and(|current| {
            let current = current.inherited_view();
            !std::ptr::eq(current.as_ref(), child) && current.is_focused_by_default()
        }) {
            return Ok(());
        }
        self.store_default_focus(None);
        let (children, count) = self.child_array();
        for index in 0..count {
            let sibling = children.lock().unwrap_or_else(|error| error.into_inner())[index].clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if sibling.inherited_view().is_focused_by_default() {
                self.store_default_focus(Some(sibling));
                return Ok(());
            }
            if Self::child_has_default_focus(sibling.as_ref()) && self.default_focus().is_none() {
                self.store_default_focus(Some(sibling));
            }
        }
        if let Some(parent) = self.view.parent()?.and_then(|parent| parent.inherited_group()) {
            parent.clear_default_focus(&self.view)?;
        }
        Ok(())
    }

    unsafe fn clear_focused_in_cluster_if_child(&self, child: &Arc<View>) -> Result<(), CallbackFailure> {
        let focused = self.fields.lock().unwrap_or_else(|error| error.into_inner()).focused_in_cluster.clone();
        if focused.is_some_and(|focused| Arc::ptr_eq(&focused.inherited_view(), child)) {
            self.clear_focused_in_cluster()?;
        }
        Ok(())
    }

    /// Clears the focused-child chain through the original outermost cluster.
    pub(super) unsafe fn clear_focused_in_cluster(&self) -> Result<(), CallbackFailure> {
        let top = self.keyboard_navigation_cluster()?;
        let clear = |group: &Self| {
            let retired = group.fields.lock().unwrap_or_else(|error| error.into_inner()).focused_in_cluster.take();
            drop(retired);
            top.as_ref().is_some_and(|top| Arc::ptr_eq(top, &group.view))
        };
        if clear(self) { return Ok(()); }
        let mut parent = self.view.parent()?.and_then(|parent| parent.inherited_group());
        while let Some(group) = parent {
            if clear(&group) { break; }
            parent = group.view.parent()?.and_then(|parent| parent.inherited_group());
        }
        Ok(())
    }
}

impl ViewGroup{
    /// Original getClipToPadding reads this same group flag, independently of nonzero padding.
    pub fn clip_to_padding(&self)->bool{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags&0x2!=0
    }
}
