// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/widget/ButtonBarLayout.java
// Copyright (C) 2015 The Android Open Source Project

//! Original ButtonBarLayout constructor, width policy and selected measurement.
//! The ANR controller hides its standard buttonPanel; positive stacking remains
//! bounded by the existing ViewGroup child-reorder capability, never fake success.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_linear_layout::LinearLayout;
use crate::native_view::{ConstructorResources, MeasureSpec, View, ViewContext, ViewGroup, ViewObject, ViewReference};
use std::sync::{Arc, Mutex};
mod r { include!(concat!(env!("OUT_DIR"), "/button_bar_layout_ids.rs")); }
struct Fields { allow_stacking: bool, last_width: i32, minimum_height: i32 }
/// SAME original LinearLayout subclass, with only its actual own Android fields.
pub struct ButtonBarLayout { linear: Arc<LinearLayout>, fields: Mutex<Fields> }
impl ButtonBarLayout {
    /// Original sole Context/AttributeSet constructor, on its original UI owner.
    /// # Safety
    /// Same real Context/parser/component and declaring source through RETURN.
    pub unsafe fn new_xml(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        parser: &mut native_system_resources_client::XmlResourceParser, source: u32) -> Result<Arc<Self>, CallbackFailure> {
        let linear = LinearLayout::new_styled_with_class(context.clone(),
            &"com.android.internal.widget.ButtonBarLayout".to_utf16_vec(),
            ids, Some(parser), source, [0, 0], None)?;
        let actual = Arc::new(Self { linear, fields: Mutex::new(Fields {
            allow_stacking: false, last_width: -1, minimum_height: 0 }) });
        let allocation: Arc<dyn ViewObject> = actual.clone();
        actual.inherited_view().bind_allocation(&allocation);
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = theme.obtain_styled_attributes_xml_classified(parser, &r::BUTTONBARLAYOUT, 0, 0)?;
        let allow = attributes.get_boolean_classified(r::BUTTONBARLAYOUT_ALLOWSTACKING, true)?;
        actual.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).allow_stacking = allow;
        attributes.recycle_classified()?;
        Ok(actual)
    }
    fn group(&self) -> Arc<ViewGroup> { self.linear.inherited_group().expect("same LinearLayout") }
    fn view(&self) -> Arc<View> { self.linear.inherited_view() }
    fn child(&self, index: usize) -> Result<Option<ViewReference>, CallbackFailure> {
        self.group().with_child_at(index, |child| child.map(|child| child.inherited_view().reference()).transpose())
    }
    fn stacked(&self) -> bool { self.linear.orientation() == 1 }
    unsafe fn set_stacked(&self, stacked: bool) -> Result<(), CallbackFailure> {
        self.linear.set_orientation(if stacked { 1 } else { 0 })?;
        self.linear.set_gravity(if stacked { 0x00800005 } else { 0x50 })?;
        let source = self.view().reference()?;
        if let Some(spacer) = source.find_view_by_id(r::SPACER as i32)? {
            spacer.view().set_visibility(if stacked { 8 } else { 4 })?;
        }
        if self.group().child_count() > 1 {
            return Err(unpaired("ButtonBarLayout positive stacking ViewGroup.bringChildToFront"));
        }
        Ok(())
    }
    fn next_visible(&self, start: usize) -> Result<Option<usize>, CallbackFailure> {
        for index in start..self.group().child_count() {
            if self.child(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.view().visibility() == 0 { return Ok(Some(index)); }
        }
        Ok(None)
    }
}
fn unpaired(message: &'static str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message)) }
impl ViewObject for ButtonBarLayout {
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.LinearLayout")
    }
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("com.android.internal.widget.ButtonBarLayout"))
    }
    fn inherited_view(&self) -> Arc<View> { self.linear.inherited_view() }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> { self.linear.inherited_group() }
    fn group_layout(&self) -> Option<&dyn crate::native_view::ViewGroupLayout> { self.linear.group_layout() }
    fn linear_layout_superclass(&self) -> Option<&LinearLayout> { Some(self.linear.as_ref()) }
    fn minimum_height(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).minimum_height.max(self.view().minimum_height())
    }
    unsafe fn on_measure(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        let size = MeasureSpec::size(width);
        let (allow, last_width) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.allow_stacking, fields.last_width)
        };
        if allow {
            if size > last_width && self.stacked() { self.set_stacked(false)?; }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_width = size;
        }
        let mut remeasure = false;
        let initial = if !self.stacked() && MeasureSpec::mode(width) == MeasureSpec::EXACTLY {
            remeasure = true; MeasureSpec::make(size, MeasureSpec::AT_MOST)
        } else { width };
        self.linear.on_measure(initial, height)?;
        let allow = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).allow_stacking;
        if allow && !self.stacked() && self.view().measured_width_and_state() & 0xff000000u32 as i32 == 0x01000000 {
            self.set_stacked(true)?;
            remeasure = true;
        }
        if remeasure { self.linear.on_measure(width, height)?; }
        let mut minimum = 0i32;
        if let Some(first) = self.next_visible(0)? {
            let child = self.child(first)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let params = child.view().layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let params = params.group_parameters().ok_or_else(|| unpaired("ButtonBarLayout same LinearLayout LP"))?;
            if !params.is_linear_layout() { return Err(unpaired("ButtonBarLayout original LinearLayout LP cast")); }
            let edges = params.margin_fields().expect("same margin superclass").margins();
            minimum = self.view().padding()[1].wrapping_add(child.view().measured_height()).wrapping_add(edges[1]).wrapping_add(edges[3]);
            if self.stacked() {
                if let Some(second) = self.next_visible(first + 1)? {
                    let second = self.child(second)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let padding = second.view().padding()[1];
                    let density = {
                        let view = self.view();
                        let context = view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                            .density().map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
                    };
                    // Java compound assignment casts the entire float sum to int.
                    minimum = (minimum as f32 + (padding as f32 + 16.0 * density)) as i32;
                }
            } else { minimum = minimum.wrapping_add(self.view().padding()[3]); }
        }
        if self.minimum_height() != minimum { self.view().set_minimum_height(minimum)?; }
        Ok(())
    }
    unsafe fn on_layout(&self, changed: bool, left: i32, top: i32, right: i32, bottom: i32) -> Result<(), CallbackFailure> {
        self.linear.on_layout(changed, left, top, right, bottom)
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
