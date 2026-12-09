// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/widget/AlertDialogLayout.java
// Copyright (C) 2016 The Android Open Source Project

//! Original AlertDialogLayout: the same LinearLayout children/LPs and panel algorithm.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_linear_layout::LinearLayout;
use crate::native_view::{ConstructorResources, LayoutParamsObject, MeasureSpec, View, ViewContext, ViewGroup,
    ViewGroupLayout, ViewObject, ViewReference, resolve_size_and_state};
use std::sync::Arc;
mod r { include!(concat!(env!("OUT_DIR"), "/alert_dialog_layout_ids.rs")); }

/// Original internal AlertDialogLayout; no parallel hierarchy or measured-size state.
pub struct AlertDialogLayout { linear: Arc<LinearLayout> }
impl AlertDialogLayout {
    /// Same four constructor forms through the actual LinearLayout superclass.
    /// # Safety
    /// Original Context/hierarchy owner, live optional AttributeSet and source through RETURN.
    pub unsafe fn new_styled(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        parser: Option<&mut native_system_resources_client::XmlResourceParser>, layout: u32, style: [u32; 2])
        -> Result<Arc<Self>, CallbackFailure> {
        let linear = LinearLayout::new_styled_with_class(context,
            &"com.android.internal.widget.AlertDialogLayout".to_utf16_vec(),
            ids, parser, layout, style, None)?;
        let actual = Arc::new(Self { linear });
        let allocation: Arc<dyn ViewObject> = actual.clone();
        actual.inherited_view().bind_allocation(&allocation);
        Ok(actual)
    }
    fn group(&self) -> Arc<ViewGroup> { self.linear.inherited_group().expect("same LinearLayout group") }
    fn view(&self) -> Arc<View> { self.linear.inherited_view() }
    fn child(&self, index: usize) -> Result<Option<ViewReference>, CallbackFailure> {
        self.group().with_child_at(index, |child| child.map(|child|
            child.inherited_view().reference()).transpose())
    }
    unsafe fn try_measure(&self, width: i32, height: i32) -> Result<bool, CallbackFailure> {
        let (mut top, mut button, mut middle) = (None, None, None);
        let count = self.group().child_count();
        for index in 0..count {
            let child = self.child(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if child.view().visibility() == 8 { continue; }
            match child.view().id() {
                id if id == r::TOP_PANEL as i32 => top = Some(child),
                id if id == r::BUTTON_PANEL as i32 => button = Some(child),
                id if id == r::CONTENT_PANEL as i32 || id == r::CUSTOM_PANEL as i32 => {
                    if middle.is_some() { return Ok(false); }
                    middle = Some(child);
                },
                _ => return Ok(false),
            }
        }
        let height_mode = MeasureSpec::mode(height);
        let height_size = MeasureSpec::size(height);
        let width_mode = MeasureSpec::mode(width);
        let mut state = 0;
        let padding = self.view().padding();
        let mut used = padding[1].wrapping_add(padding[3]);
        if let Some(top) = &top {
            top.measure(width, 0)?;
            used = used.wrapping_add(top.view().measured_height());
            state |= top.view().measured_state();
        }
        let mut button_height = 0;
        let mut button_wants = 0;
        if let Some(button) = &button {
            button.measure(width, 0)?;
            button_height = minimum_height(button)?;
            button_wants = button.view().measured_height().wrapping_sub(button_height);
            used = used.wrapping_add(button_height);
            state |= button.view().measured_state();
        }
        let mut middle_height = 0;
        if let Some(middle) = &middle {
            let spec = if height_mode == 0 { 0 }
                else { MeasureSpec::make(height_size.wrapping_sub(used).max(0), height_mode) };
            middle.measure(width, spec)?;
            middle_height = middle.view().measured_height();
            used = used.wrapping_add(middle_height);
            state |= middle.view().measured_state();
        }
        let mut remaining = height_size.wrapping_sub(used);
        if let Some(button) = &button {
            used = used.wrapping_sub(button_height);
            let give = remaining.min(button_wants);
            if give > 0 { remaining = remaining.wrapping_sub(give); button_height = button_height.wrapping_add(give); }
            button.measure(width, MeasureSpec::make(button_height, MeasureSpec::EXACTLY))?;
            used = used.wrapping_add(button.view().measured_height());
            state |= button.view().measured_state();
        }
        if let Some(middle) = middle.filter(|_| remaining > 0) {
            used = used.wrapping_sub(middle_height);
            middle_height = middle_height.wrapping_add(remaining);
            middle.measure(width, MeasureSpec::make(middle_height, height_mode))?;
            used = used.wrapping_add(middle.view().measured_height());
            state |= middle.view().measured_state();
        }
        let mut max_width = 0;
        for index in 0..count {
            let child = self.child(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if child.view().visibility() != 8 { max_width = max_width.max(child.view().measured_width()); }
        }
        let padding = self.view().resolved_padding()?;
        max_width = max_width.wrapping_add(padding[0]).wrapping_add(padding[2]);
        self.view().set_measured_dimension(self,
            resolve_size_and_state(max_width, width, state), resolve_size_and_state(used, height, 0))?;
        if width_mode != MeasureSpec::EXACTLY {
            let uniform = MeasureSpec::make(self.view().measured_width(), MeasureSpec::EXACTLY);
            for index in 0..count {
                let child = self.child(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if child.view().visibility() == 8 { continue; }
                let lp = linear_params(&child)?;
                if lp.base().size().0 == -1 {
                    let old = lp.base().size().1;
                    lp.base().set_height(child.view().measured_height());
                    self.group().measure_child_with_margins(&child, uniform, 0, height, 0)?;
                    // Original restoration is not finally: a child CF leaves the prefix.
                    lp.base().set_height(old);
                }
            }
        }
        Ok(true)
    }
}
fn minimum_height(view: &ViewReference) -> Result<i32, CallbackFailure> {
    let height = view.allocation()?.minimum_height();
    if height > 0 { return Ok(height); }
    if let Some(group) = view.allocation()?.inherited_group() {
        if group.child_count() == 1 {
            return group.with_child_at(0, |child| minimum_height(&child
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.inherited_view().reference()?));
        }
    }
    Ok(0)
}
fn linear_params(view: &ViewReference) -> Result<Arc<dyn LayoutParamsObject>, CallbackFailure> {
    let params = view.view().layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let failed = || native_throwable_sdk::class_cast_message(Some(
        &"LayoutParams cannot be cast to android.widget.LinearLayout$LayoutParams".to_utf16_vec()));
    let params = params.group_parameters().cloned().ok_or_else(failed)?;
    if !params.is_linear_layout() { return Err(failed()); }
    Ok(params)
}
impl ViewObject for AlertDialogLayout {
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.LinearLayout")
    }
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("com.android.internal.widget.AlertDialogLayout"))
    }
    fn inherited_view(&self) -> Arc<View> { self.linear.inherited_view() }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> { self.linear.inherited_group() }
    fn group_layout(&self) -> Option<&dyn ViewGroupLayout> { Some(self.linear.as_ref()) }
    fn linear_layout_superclass(&self) -> Option<&LinearLayout> { Some(self.linear.as_ref()) }
    unsafe fn on_measure(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        if !self.try_measure(width, height)? { self.linear.on_measure(width, height)?; }
        Ok(())
    }
    unsafe fn on_layout(&self, _: bool, left: i32, top: i32, right: i32, bottom: i32) -> Result<(), CallbackFailure> {
        let padding = self.view().padding();
        let child_right = right.wrapping_sub(left).wrapping_sub(padding[2]);
        let space = right.wrapping_sub(left).wrapping_sub(padding[0]).wrapping_sub(padding[2]);
        let total = self.view().measured_height();
        let gravity = self.linear.gravity();
        let mut child_top = match gravity & 0x70 {
            0x50 => padding[1].wrapping_add(bottom.wrapping_sub(top).wrapping_sub(total)),
            0x10 => padding[1].wrapping_add(bottom.wrapping_sub(top).wrapping_sub(total) / 2),
            _ => padding[1],
        };
        let divider = match self.linear.divider_drawable() {
            Some(divider) => {
                let handle = divider.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle();
                crate::native_graphics_drawable::borrow_instance(handle).intrinsic_height()?
            },
            None => 0,
        };
        for index in 0..self.group().child_count() {
            let Some(child) = self.child(index)? else { continue; };
            if child.view().visibility() == 8 { continue; }
            let width = child.view().measured_width(); let height = child.view().measured_height();
            let lp = linear_params(&child)?;
            let mut child_gravity = lp.linear_values().expect("same LinearLayout LP").1;
            if child_gravity < 0 { child_gravity = gravity & 0x0080_0007; }
            let absolute = crate::native_view_gravity::absolute(child_gravity, self.view().layout_direction()? == 1);
            let margins = lp.margin_fields().expect("same LinearLayout margin superclass").margins();
            let child_left = match absolute & 7 {
                1 => padding[0].wrapping_add(space.wrapping_sub(width) / 2).wrapping_add(margins[0]).wrapping_sub(margins[2]),
                5 => child_right.wrapping_sub(width).wrapping_sub(margins[2]),
                _ => padding[0].wrapping_add(margins[0]),
            };
            if self.linear.has_divider_before_child_at(index)? { child_top = child_top.wrapping_add(divider); }
            child_top = child_top.wrapping_add(margins[1]);
            child.layout(child_left, child_top, child_left.wrapping_add(width), child_top.wrapping_add(height))?;
            child_top = child_top.wrapping_add(height).wrapping_add(margins[3]);
        }
        Ok(())
    }
    unsafe fn on_draw(&self, canvas: &crate::native_view::DrawingCanvas<'_>) -> Result<(), CallbackFailure> { self.linear.on_draw(canvas) }
    unsafe fn on_rtl_properties_changed(&self, direction: i32) -> Result<(), CallbackFailure> { self.linear.on_rtl_properties_changed(direction) }
    fn get_baseline(&self) -> Result<i32, CallbackFailure> { self.linear.get_baseline() }
    fn on_finish_inflate(&self) -> Result<(), CallbackFailure> { self.linear.on_finish_inflate() }
    fn resolve_layout_params(&self) -> Result<(), CallbackFailure> { self.linear.resolve_layout_params() }
    fn resolve_layout_params_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.linear.resolve_layout_params_in_read(read)
    }
    fn on_set_alpha(&self, alpha: i32) -> Result<bool, CallbackFailure> { self.linear.on_set_alpha(alpha) }
    fn has_transient_state(&self) -> bool { self.linear.has_transient_state() }
    unsafe fn invalidate_drawable(&self, who: *const std::ffi::c_void) -> Result<(), CallbackFailure> { self.linear.invalidate_drawable(who) }
}
