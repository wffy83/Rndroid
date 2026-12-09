// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/navigationbar/buttons/ReverseLinearLayout.java
// Copyright (C) 2016 The Android Open Source Project

//! ReverseLinearLayout, the original owner of vertical navigation order and layout parameters.
use native_handler_runtime::CallbackFailure;
use native_linear_layout_client::LinearLayout;
use native_relative_layout_client::RelativeLayout;
use native_system_resources_client::XmlParserSdkView;
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{
    ConstructorContext, LayoutParams, View, ViewCallbacks, ViewClass, ViewOverrides, ViewResult,
};
use std::cell::Cell;

pub(crate) const NAME: &str = "com.android.systemui.navigationbar.buttons.ReverseLinearLayout";
const RTL: i32 = 1;
const TOP: i32 = 0x30;
const BOTTOM: i32 = 0x50;
const WRAPPER: &str = "com.android.systemui.navigationbar.buttons.ReverseLinearLayout$ReverseRelativeLayout";

static CLASS: ViewClass<ReverseLinearLayout> = ViewClass::new();
static WRAPPER_CLASS: ViewClass<i32> = ViewClass::new();

struct ReverseLinearLayout {
    reversed: Cell<bool>,
    alternative: Cell<bool>,
}

pub(crate) fn construct(context: &ConstructorContext, xml: &XmlParserSdkView)
    -> Result<ViewResult, CallbackFailure> {
    let fields = ReverseLinearLayout { reversed: Cell::new(false), alternative: Cell::new(false) };
    LinearLayout::new_subclass(context, Some(xml), &NAME.encode_utf16().collect::<Vec<_>>(),
        CLASS.declare::<ReverseLinearCallbacks>(fields, NAME))
}

impl ReverseLinearLayout {
    fn update_order(&self, layout: &View) -> Result<(), CallbackFailure> {
        let reversed = (layout.layout_direction()? == RTL) ^ self.alternative.get();
        if self.reversed.get() == reversed {
            return Ok(());
        }
        let count = layout.child_count()?;
        let mut children = Vec::new();
        children.try_reserve_exact(count as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for index in (0..count).rev() {
            children.push(layout.child_at(index)?.ok_or_else(null_pointer_failure)?);
        }
        layout.remove_all_views()?;
        for child in children {
            // The original reorder explicitly invokes super.addView. Applying
            // reverseParams again would undo the child's rotated size/padding.
            layout.add_view_default(Some(child.view()))?;
        }
        self.reversed.set(reversed);
        Ok(())
    }
}

/// Original setAlternativeOrder. Ordinary horizontal LinearLayout instances
/// have no such callback, so the caller leaves them on their native RTL path.
pub(crate) fn set_alternative_order(layout: &ViewResult, alternative: bool)
    -> Result<(), CallbackFailure> {
    if !layout.class_name().iter().copied().eq(NAME.encode_utf16()) {
        return Ok(());
    }
    let layout = CLASS.borrow(layout)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    layout.fields().alternative.set(alternative);
    layout.fields().update_order(layout.view())
}

/// The original NavigationBarInflaterView.addView overloads call this
/// declaring object's reverseParams before invoking native LinearLayout.
pub(crate) fn add_inflated_child(layout: &ViewResult, child: &ViewResult,
    params: Option<&LayoutParams>)
    -> Result<(), CallbackFailure> {
    let view = layout.view();
    if !layout.class_name().iter().copied().eq(NAME.encode_utf16()) {
        return match params {
            Some(params) => view.add_view(Some(child.view()), -1, params),
            None => view.add_view_default(Some(child.view())),
        };
    }
    let layout = CLASS.borrow(layout)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    let reversed = layout.fields().reversed.get();
    reverse_params(child, params, reversed)?;
    let index = if reversed { 0 } else { -1 };
    match params {
        Some(params) => view.add_view(Some(child.view()), index, params),
        None => view.add_view_at(Some(child.view()), index),
    }
}

/// LayoutInflater's timed or weighted wrapper, with the original undivided child.
pub(crate) fn wrap(context: &ConstructorContext, child: &ViewResult,
    gravity: i32, params: &LayoutParams) -> Result<ViewResult, CallbackFailure> {
    let declaration = WRAPPER_CLASS.declare_inherited(gravity, WRAPPER)
        .with_simple_name("ReverseRelativeLayout");
    let wrapper = RelativeLayout::new_subclass(context, None, 0,
        &WRAPPER.encode_utf16().collect::<Vec<_>>(), declaration)?;
    let [width, height] = child.view().layout_params()?.ok_or_else(null_pointer_failure)?.size()?;
    let child_params = LayoutParams::new(width, height)?;
    let view = wrapper.view();
    RelativeLayout::set_gravity(view, gravity)?;
    view.add_view(Some(child.view()), -1, &child_params)?;
    view.set_layout_params(Some(params))?;
    view.set_clip_children(false)?;
    view.set_clip_to_padding(false)?;
    Ok(wrapper)
}

fn reverse_params(child: &ViewResult, params: Option<&LayoutParams>, reversed: bool)
    -> Result<(), CallbackFailure> {
    let view = child.view();
    if child.class_name().iter().copied().eq(WRAPPER.encode_utf16()) {
        let declared = WRAPPER_CLASS.borrow(child)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let gravity = *declared.fields();
        let adjusted = match (gravity, reversed) {
            (TOP, true) => BOTTOM,
            (BOTTOM, true) => TOP,
            _ => gravity,
        };
        if matches!(gravity, TOP | BOTTOM) && RelativeLayout::gravity(view)? != adjusted {
            RelativeLayout::set_gravity(view, adjusted)?;
        }
        reverse_group(view, reversed)?;
    }
    let [left, top, right, bottom] = view.padding()?;
    if left == right && top == bottom {
        view.set_padding([top, left, top, left])?;
    }
    let owned = if params.is_none() { view.layout_params()? } else { None };
    if let Some(params) = params.or(owned.as_ref()) {
        let [width, height] = params.size()?;
        params.set_size_fields(height, width)?;
    }
    Ok(())
}

fn reverse_group(group: &View, reversed: bool) -> Result<(), CallbackFailure> {
    for index in 0..group.child_count()? {
        let child = group.child_at(index)?.ok_or_else(null_pointer_failure)?;
        reverse_params(&child, None, reversed)?;
        if child.is_view_group() {
            reverse_group(child.view(), reversed)?;
        }
    }
    Ok(())
}

struct ReverseLinearCallbacks;

impl ViewOverrides<ReverseLinearLayout> for ReverseLinearCallbacks {
    const CALLBACKS: ViewCallbacks<ReverseLinearLayout> = ViewCallbacks {
        on_finish_inflate: Some(|entry| entry.fields().update_order(entry.view())),
        on_rtl_properties_changed: Some(|entry, _| entry.fields().update_order(entry.view())),
        ..ViewCallbacks::INHERITED
    };
}
