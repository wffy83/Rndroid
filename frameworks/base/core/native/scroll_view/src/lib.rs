// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/ScrollView.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ScrollView allocation used by AlertController's real content hierarchy.
//! Scrolling/gesture branches require their actual state; they are never canned false.
use native_handler_runtime::CallbackFailure;
use crate::native_view::{ConstructorResources, LayoutParamsObject, MeasureSpec, View, ViewContext,
    ViewGroup, ViewGroupLayout, ViewObject, ViewReference};
use crate::native_frame_layout::FrameLayout;
use std::sync::{Arc, Mutex};
mod r { include!(concat!(env!("OUT_DIR"), "/scroll_view_ids.rs")); }
mod sdk;
mod fling;
mod keyboard;
mod reveal;
pub(crate) mod saved_state;
mod touch;
struct Fields {
    fill_viewport: bool,
    smooth_scrolling_enabled: bool,
    last_smooth_scroll: i64,
    is_layout_dirty: bool,
    child_to_scroll_to: Option<crate::native_view::ViewWeakBinding>,
    saved_state: Option<crate::native_abs_saved_state::SavedStateLease>,
    touch: touch::TouchState,
    fling_span: Option<crate::native_strictmode_runtime::NativeStrictModeSpan>,
}
/// Same original ScrollView, embedding the actual FrameLayout superclass.
pub struct ScrollView {
    frame: Arc<FrameLayout>,
    top: crate::native_edge_effect::EdgeEffect,
    bottom: crate::native_edge_effect::EdgeEffect,
    scroller: Mutex<crate::native_over_scroller::OverScroller>,
    touch_slop: i32, minimum_velocity: i32, maximum_velocity: i32,
    overscroll_distance: i32, overfling_distance: i32, vertical_scroll_factor: f32,
    fields: Mutex<Fields>,
}
impl Drop for ScrollView {
    fn drop(&mut self) {
        self.finish_scroll_span();
        self.finish_fling_span();
    }
}
impl ScrollView {
    /// Original XML constructor chooses scrollViewStyle, then the same 4-arg body.
    /// # Safety
    /// Real Context/AttributeSet/source on the actual original hierarchy owner.
    pub unsafe fn new_xml(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        parser: &mut native_system_resources_client::XmlResourceParser, layout: u32)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled(context, ids, Some(parser), layout, [r::SCROLL_VIEW_STYLE, 0])
    }
    /// Original constructor chain; EdgeEffects/init precede the ScrollView styled array.
    /// # Safety
    /// Same original Context/optional parser and enclosing component through RETURN.
    pub unsafe fn new_styled(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        mut parser: Option<&mut native_system_resources_client::XmlResourceParser>, layout: u32, style: [u32; 2])
        -> Result<Arc<Self>, CallbackFailure> {
        let frame = FrameLayout::new_styled_with_class_and_style(context.clone(),
            crate::native_view::declaration_name!("android.widget.ScrollView"), ids,
            parser.as_deref_mut(), layout, style, None)?;
        let top = crate::native_edge_effect::EdgeEffect::new_with_styled_attributes(|| {
            let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            match parser.as_deref_mut() {
                Some(parser) => theme.obtain_styled_attributes_xml_classified(parser,
                    &native_system_resources_client::styleables::EDGEEFFECT, 0, 0),
                None => theme.obtain_styled_attributes_null_classified(&native_system_resources_client::styleables::EDGEEFFECT, 0, 0),
            }
        })?;
        let bottom = crate::native_edge_effect::EdgeEffect::new_with_styled_attributes(|| {
            let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            match parser.as_deref_mut() {
                Some(parser) => theme.obtain_styled_attributes_xml_classified(parser,
                    &native_system_resources_client::styleables::EDGEEFFECT, 0, 0),
                None => theme.obtain_styled_attributes_null_classified(&native_system_resources_client::styleables::EDGEEFFECT, 0, 0),
            }
        })?;
        let scroller = crate::native_over_scroller::OverScroller::new(context.as_ref())?;
        frame.view().set_focusable(1)?;
        frame.group().set_descendant_focusability(0x40000)?;
        frame.view().set_will_not_draw(false)?;
        let config = crate::native_view_configuration::ViewConfiguration::get(context.as_ref(), &ids.configuration)?;
        let touch_slop = config.scaled_touch_slop();
        let min_velocity = config.scaled_minimum_fling_velocity();
        let max_velocity = config.scaled_maximum_fling_velocity();
        let overscroll = config.scaled_overscroll_distance();
        let overfling = config.scaled_overfling_distance();
        let factor = config.scaled_vertical_scroll_factor();
        let actual = Arc::new(Self { frame, top, bottom, scroller: Mutex::new(scroller),
            touch_slop, minimum_velocity: min_velocity, maximum_velocity: max_velocity,
            overscroll_distance: overscroll, overfling_distance: overfling, vertical_scroll_factor: factor,
            fields: Mutex::new(Fields { fill_viewport: false, smooth_scrolling_enabled: true,
                last_smooth_scroll: 0, is_layout_dirty: true,
                child_to_scroll_to: None, saved_state: None, touch: touch::TouchState::new(),
                fling_span: None }) });
        let allocation: Arc<dyn ViewObject> = actual.clone();
        actual.frame.view().bind_allocation(&allocation);
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = match parser {
            Some(parser) => theme.obtain_styled_attributes_xml_classified(parser, &r::SCROLLVIEW, style[0], style[1]),
            None => theme.obtain_styled_attributes_null_classified(&r::SCROLLVIEW, style[0], style[1]),
        }?;
        actual.frame.view().save_attribute_data_for_styleable()?;
        actual.set_fill_viewport(attributes.get_boolean_classified(r::SCROLLVIEW_FILLVIEWPORT, false)?)?;
        attributes.recycle_classified()?;
        let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = crate::native_system_resources::configuration_for_resources(&resources)?;
        if configuration.with_fields(|config| config.ui_mode) == 6 {
            actual.frame.view().set_reveal_on_focus_hint(false);
        }
        Ok(actual)
    }
    /// Original setter requests layout only on a real value change.
    pub fn set_fill_viewport(&self, fill: bool) -> Result<(), CallbackFailure> {
        let changed = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.fill_viewport == fill { false } else { fields.fill_viewport = fill; true }
        };
        if changed { self.frame.view().request_layout()?; }
        Ok(())
    }
    fn is_fill_viewport(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fill_viewport
    }
    fn child(&self) -> Result<Option<ViewReference>, CallbackFailure> {
        self.frame.group().with_child_at(0, |child| child.map(|child| child.inherited_view().reference()).transpose())
    }
    fn can_scroll(&self) -> Result<bool, CallbackFailure> {
        let Some(child) = self.child()? else { return Ok(false); };
        let padding = self.frame.view().padding();
        Ok(self.frame.view().height() < child.view().height().wrapping_add(padding[1]).wrapping_add(padding[3]))
    }
}

fn frame_params(child: &ViewReference) -> Result<Arc<dyn LayoutParamsObject>, CallbackFailure> {
    let params = child.view().layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let fail = || native_throwable_sdk::class_cast_message(Some(crate::native_view::declaration_name!(
        "LayoutParams cannot be cast to android.widget.FrameLayout$LayoutParams")));
    let params = params.group_parameters().cloned().ok_or_else(fail)?;
    if !params.is_frame_layout() { return Err(fail()); }
    Ok(params)
}
impl ScrollView {
    fn is_smooth_scrolling_enabled(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).smooth_scrolling_enabled
    }

    fn set_smooth_scrolling_enabled(&self, enabled: bool) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).smooth_scrolling_enabled = enabled;
    }

    fn set_edge_effect_color(&self, color: u32) {
        self.top.set_color(color);
        self.bottom.set_color(color);
    }

    fn set_top_edge_effect_color(&self, color: u32) { self.top.set_color(color); }
    fn set_bottom_edge_effect_color(&self, color: u32) { self.bottom.set_color(color); }
    fn top_edge_effect_color(&self) -> u32 { self.top.color() }
    fn bottom_edge_effect_color(&self) -> u32 { self.bottom.color() }
    fn max_scroll_amount(&self) -> i32 { (0.5 * self.frame.view().height() as f32) as i32 }

    unsafe fn smooth_scroll_by(&self, x: i32, y: i32) -> Result<(), CallbackFailure> {
        unsafe { self.animate_scroll_delta(x, y) }
    }

    unsafe fn smooth_scroll_to(&self, x: i32, y: i32) -> Result<(), CallbackFailure> {
        let [old_x, old_y] = self.frame.view().scroll();
        unsafe { self.animate_scroll_delta(x.wrapping_sub(old_x), y.wrapping_sub(old_y)) }
    }

    pub(crate) unsafe fn measure_child(&self, child: &ViewReference, spec: [i32; 2])
        -> Result<(), CallbackFailure> {
        let params = child.view().layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { self.measure_scroll_child(child, spec, params.size().0, [0, 0]) }
    }

    unsafe fn measure_scroll_child(&self, child: &ViewReference, spec: [i32; 2],
        width: i32, used: [i32; 2]) -> Result<(), CallbackFailure> {
        let [left, top, right, bottom] = self.frame.view().padding();
        let width = ViewGroup::child_measure_spec(spec[0], left.wrapping_add(right).wrapping_add(used[0]), width);
        let available = MeasureSpec::size(spec[1]).wrapping_sub(top).wrapping_sub(bottom).wrapping_sub(used[1]);
        let height = MeasureSpec::safe_make(available.max(0), MeasureSpec::UNSPECIFIED);
        unsafe { child.measure(width, height) }
    }
}

#[allow(private_interfaces, reason = "Accessibility events stay in Framework")]
impl ViewObject for ScrollView {
    unsafe fn perform_accessibility_action_internal(&self, action: i32,
        arguments: Option<&crate::native_bundle_object::BundleReference>,
    ) -> Result<bool, CallbackFailure> {
        use crate::native_accessibility_node_info::action as actions;
        let view = self.frame.view();
        if unsafe { view.perform_accessibility_action_super(self, action, arguments)? } { return Ok(true); }
        if !view.is_enabled() { return Ok(false); }
        let [_, top, _, bottom] = view.padding();
        let viewport = view.height().wrapping_sub(bottom).wrapping_sub(top);
        let y = view.scroll()[1];
        let target = match action {
            actions::SCROLL_FORWARD | actions::SCROLL_DOWN => y.wrapping_add(viewport).min(self.scroll_range()?),
            actions::SCROLL_BACKWARD | actions::SCROLL_UP => y.wrapping_sub(viewport).max(0),
            _ => return Ok(false),
        };
        if target == y { return Ok(false); }
        unsafe { self.smooth_scroll_to(0, target)?; }
        Ok(true)
    }
    unsafe fn initialize_accessibility_node(
        &self, node: &mut crate::native_accessibility_node_info::AccessibilityNode,
    ) -> Result<(), CallbackFailure> {
        let view = self.frame.view();
        unsafe { view.initialize_accessibility_node_super(self, node)?; }
        if view.is_enabled() {
            let range = self.scroll_range()?;
            let y = view.scroll()[1];
            if range > 0 { node.add_vertical_scroll_actions(y > 0, y < range); }
        }
        Ok(())
    }
    unsafe fn initialize_accessibility_event(
        &self, event: &mut crate::native_accessibility_manager::event::AccessibilityEvent,
    ) -> Result<(), CallbackFailure> {
        unsafe { self.frame.view().initialize_accessibility_event_super(self, event)?; }
        event.record.set_scrollable(self.scroll_range()? > 0);
        event.record.max_scroll = [self.frame.view().scroll()[0], self.scroll_range()?];
        Ok(())
    }
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.ScrollView")
    }
    unsafe fn on_request_focus_in_descendants(&self, direction: i32, previous: Option<&crate::native_rect::Rect>)
        -> Result<bool, CallbackFailure> {
        unsafe { self.request_focus_in_visible_descendants(direction, previous) }
    }
    unsafe fn on_intercept_touch_event_super(&self, event: &crate::native_motion_event::MotionEvent)
        -> Result<bool, CallbackFailure> {
        unsafe { self.intercept_scroll_touch(event) }
    }
    unsafe fn on_touch_event_super(&self, event: &crate::native_motion_event::MotionEvent)
        -> Result<bool, CallbackFailure> {
        unsafe { self.handle_scroll_touch(event) }
    }
    unsafe fn request_disallow_intercept_touch_event(&self, disallow: bool) -> Result<(), CallbackFailure> {
        if disallow { self.recycle_scroll_velocity_tracker()?; }
        unsafe { self.frame.group().request_disallow_intercept_super(disallow) }
    }
    unsafe fn on_detached_from_window(&self) -> Result<(), CallbackFailure> {
        self.frame.group().on_detached_from_window_super();
        self.finish_scroll_span();
        self.finish_fling_span();
        Ok(())
    }
    unsafe fn on_generic_motion_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        if event.action() == crate::native_view::generic_motion::ACTION_SCROLL {
            return unsafe { self.scroll_wheel(event) };
        }
        Ok(false)
    }
    unsafe fn scroll_to(&self, x: i32, y: i32) -> Result<(), CallbackFailure> {
        unsafe { ScrollView::scroll_to(self, x, y) }
    }
    unsafe fn on_start_nested_scroll(&self, _child: &ViewReference, _target: &ViewReference,
        axes: i32) -> Result<bool, CallbackFailure> {
        Ok(axes & crate::native_view::SCROLL_AXIS_VERTICAL != 0)
    }
    unsafe fn on_nested_scroll_accepted(&self, _child: &ViewReference, _target: &ViewReference,
        axes: i32) -> Result<(), CallbackFailure> {
        self.frame.group().set_nested_scroll_axes(axes);
        unsafe { self.frame.view().start_nested_scroll(crate::native_view::SCROLL_AXIS_VERTICAL)? };
        Ok(())
    }
    unsafe fn on_nested_scroll(&self, _target: &ViewReference, _consumed: [i32; 2],
        [_, dy]: [i32; 2]) -> Result<(), CallbackFailure> {
        let view = self.frame.view();
        let [x, old_y] = view.scroll();
        unsafe { self.scroll_to(x, old_y.wrapping_add(dy))? };
        let consumed = view.scroll()[1].wrapping_sub(old_y);
        unsafe { view.dispatch_nested_scroll([0, consumed], [0, dy.wrapping_sub(consumed)], None)? };
        Ok(())
    }
    unsafe fn on_nested_fling(&self, _target: &ViewReference, [_, velocity_y]: [f32; 2], consumed: bool)
        -> Result<bool, CallbackFailure> {
        if consumed { return Ok(false); }
        unsafe { self.fling_with_nested_dispatch(velocity_y as i32)? };
        Ok(true)
    }
    fn should_delay_child_pressed_state_super(&self)->bool{true}
    unsafe fn request_child_rectangle_on_screen(&self, child: &ViewReference, rect: &mut [i32; 4],
        immediate: bool) -> Result<bool, CallbackFailure> {
        child.view().offset_content_rect_into_parent(rect);
        unsafe { self.scroll_to_child_rect(*rect, immediate) }
    }
    unsafe fn compute_vertical_scroll_range_super(&self) -> Result<i32, CallbackFailure> {
        let view = self.frame.view();
        let count = self.frame.group().child_count();
        let padding = view.padding();
        let content = view.height().wrapping_sub(padding[3]).wrapping_sub(padding[1]);
        if count == 0 { return Ok(content); }
        let child = self.child()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut range = child.view().bounds()[3];
        let scroll = view.scroll()[1];
        let bottom = range.wrapping_sub(content).max(0);
        if scroll < 0 { range = range.wrapping_sub(scroll); }
        else if scroll > bottom { range = range.wrapping_add(scroll.wrapping_sub(bottom)); }
        Ok(range)
    }
    unsafe fn compute_vertical_scroll_offset_super(&self) -> Result<i32, CallbackFailure> {
        Ok(self.frame.view().scroll()[1].max(0))
    }
    unsafe fn vertical_fading_edge_strengths(&self) -> Result<[f32; 2], CallbackFailure> {
        let Some(child) = self.child()? else { return Ok([0.0; 2]); };
        let view = self.frame.view();
        let length = view.vertical_fading_edge_length();
        let y = view.scroll()[1];
        let bottom_edge = view.height().wrapping_sub(view.padding()[3]);
        let span = child.view().bounds()[3].wrapping_sub(y).wrapping_sub(bottom_edge);
        Ok([y, span].map(|remaining| {
            if remaining < length { remaining as f32 / length as f32 } else { 1.0 }
        }))
    }
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("android.widget.ScrollView"))
    }
    fn inherited_view(&self) -> Arc<View> { self.frame.view().clone() }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> { Some(self.frame.group().clone()) }
    fn frame_layout_superclass(&self) -> Option<&FrameLayout> { Some(self.frame.as_ref()) }
    fn scroll_view_superclass(&self) -> Option<&ScrollView> { Some(self) }
    fn group_layout(&self) -> Option<&dyn ViewGroupLayout> { Some(self) }
    fn request_layout_override(&self, view: &View) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_layout_dirty = true;
        view.request_layout_super()
    }
    unsafe fn on_measure(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        self.frame.on_measure_super(self, width, height)?;
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fill_viewport { return Ok(()); }
        let mode = MeasureSpec::mode(height);
        if mode == 0 { return Ok(()); }
        let Some(child) = self.child()? else { return Ok(()); };
        let context = self.frame.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let target = context.application_target_sdk()?;
        let lp = frame_params(&child)?;
        let padding = self.frame.view().padding();
        let margins = lp.margin_fields().expect("same FrameLayout margin fields").margins();
        let (width_padding, height_padding) = if target >= 23 {
            (padding[0].wrapping_add(padding[2]).wrapping_add(margins[0]).wrapping_add(margins[2]),
             padding[1].wrapping_add(padding[3]).wrapping_add(margins[1]).wrapping_add(margins[3]))
        } else { (padding[0].wrapping_add(padding[2]), padding[1].wrapping_add(padding[3])) };
        let desired = self.frame.view().measured_height().wrapping_sub(height_padding);
        if child.view().measured_height() < desired {
            let child_width = ViewGroup::child_measure_spec(width, width_padding, lp.base().size().0);
            child.measure(child_width, MeasureSpec::make(desired, MeasureSpec::EXACTLY))?;
        }
        Ok(())
    }
    unsafe fn measure_child_with_margins(&self, child: &ViewReference, spec: [i32; 2], used: [i32; 2]) -> Result<(), CallbackFailure> {
        let params = child.view().layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bad_params = || native_throwable_sdk::class_cast_message(Some(crate::native_view::declaration_name!(
            "LayoutParams cannot be cast to android.view.ViewGroup$MarginLayoutParams")));
        let params = params.group_parameters().ok_or_else(bad_params)?;
        let [left, top, right, bottom] = params.margin_fields().ok_or_else(bad_params)?.margins();
        let used = [left.wrapping_add(right).wrapping_add(used[0]), top.wrapping_add(bottom).wrapping_add(used[1])];
        unsafe { self.measure_scroll_child(child, spec, params.base().size().0, used) }
    }
    unsafe fn on_layout(&self, changed: bool, left: i32, top: i32, right: i32, bottom: i32) -> Result<(), CallbackFailure> {
        self.frame.on_layout(changed, left, top, right, bottom)?;
        unsafe { self.finish_scroll_layout(bottom.wrapping_sub(top)) }
    }
    unsafe fn dispatch_key_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        if self.frame.group().dispatch_key_event_super(self, event)? { return Ok(true); }
        self.execute_key_event(event)
    }
    unsafe fn draw_super_in_read(&self, canvas: &crate::native_view::DrawingCanvas<'_>, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.frame.view().draw_super(self, canvas, read)?;
        unsafe { self.draw_scroll_edges(canvas) }
    }
    unsafe fn compute_scroll(&self) -> Result<(), CallbackFailure> {
        unsafe { self.compute_fling() }
    }
    unsafe fn on_size_changed(&self, _: i32, _: i32, _: i32, old_height: i32) -> Result<(), CallbackFailure> {
        unsafe { self.reveal_after_resize(old_height) }
    }
    unsafe fn on_save_instance_state(&self) -> Result<Option<crate::native_abs_saved_state::SavedStateLease>, CallbackFailure> {
        unsafe { self.save_scroll_state() }
    }
    unsafe fn on_restore_instance_state(&self, state: Option<&crate::native_abs_saved_state::SavedStateLease>)
        -> Result<(), CallbackFailure> {
        unsafe { self.restore_scroll_state(state) }
    }
    fn on_finish_inflate(&self) -> Result<(), CallbackFailure> { self.frame.on_finish_inflate() }
    fn resolve_layout_params(&self) -> Result<(), CallbackFailure> { self.frame.resolve_layout_params() }
    fn resolve_layout_params_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.frame.resolve_layout_params_in_read(read)
    }
    fn on_set_alpha(&self, alpha: i32) -> Result<bool, CallbackFailure> { self.frame.on_set_alpha(alpha) }
    fn has_transient_state(&self) -> bool { self.frame.has_transient_state() }
    unsafe fn invalidate_drawable(&self, who: *const std::ffi::c_void) -> Result<(), CallbackFailure> { self.frame.invalidate_drawable(who) }
}
impl ScrollView {
    unsafe fn scroll_to(&self, x: i32, y: i32) -> Result<(), CallbackFailure> {
        if let Some(child) = self.child()? {
            let padding = self.frame.view().padding();
            let x = clamp(x, self.frame.view().width().wrapping_sub(padding[0]).wrapping_sub(padding[2]), child.view().width());
            let y = clamp(y, self.frame.view().height().wrapping_sub(padding[1]).wrapping_sub(padding[3]), child.view().height());
            if [x, y] != self.frame.view().scroll() { self.frame.view().scroll_to(x, y)?; }
        }
        Ok(())
    }
}
fn clamp(value: i32, extent: i32, child: i32) -> i32 {
    if extent >= child || value < 0 { 0 } else if extent.wrapping_add(value) > child { child.wrapping_sub(extent) } else { value }
}
impl ViewGroupLayout for ScrollView {
    fn check_add_view(&self, group: &ViewGroup) -> Result<(), CallbackFailure> {
        if group.child_count() > 0 { return Err(native_throwable_sdk::illegal_state_message(Some(crate::native_view::declaration_name!(
            "ScrollView can host only one direct child")))); }
        Ok(())
    }
    fn default_layout_params(&self) -> Result<Option<Arc<dyn LayoutParamsObject>>, CallbackFailure> { self.frame.default_layout_params() }
    fn on_view_added(&self, child: &Arc<dyn ViewObject>, source:Option<&crate::native_view::ViewReference>, child_source:Option<&crate::native_view::ViewReference>) -> Result<(), CallbackFailure> { self.frame.on_view_added(child,source,child_source) }
    fn on_view_removed(&self, child: &Arc<dyn ViewObject>, source:Option<&crate::native_view::ViewReference>, child_source:Option<&crate::native_view::ViewReference>) -> Result<(), CallbackFailure> { self.frame.on_view_removed(child,source,child_source) }
    unsafe fn generate_layout_params(&self, parser: &mut native_system_resources_client::XmlResourceParser) -> Result<Arc<dyn LayoutParamsObject>, CallbackFailure> { self.frame.generate_layout_params(parser) }
    fn check_layout_params(&self, params: &Arc<dyn LayoutParamsObject>) -> Result<bool, CallbackFailure> { self.frame.check_layout_params(params) }
    fn copy_layout_params(&self, params: &Arc<dyn LayoutParamsObject>) -> Result<Arc<dyn LayoutParamsObject>, CallbackFailure> { self.frame.copy_layout_params(params) }
    fn copy_window_layout_params(&self, size: (i32, i32))
        -> Result<Arc<dyn LayoutParamsObject>, CallbackFailure> {
        self.frame.copy_window_layout_params(size)
    }
}
