// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/navigationbar/gestural/NavigationHandle.java
// Copyright (C) 2020 The Android Open Source Project

//! NavigationHandle uses the actual themed colors and the shared View/Canvas renderer.
use crate::{dark_icon_dispatcher::argb, navigation_bar::layout_ids};
use native_canvas_sdk::Canvas;
use native_graphics_paint_client::Paint;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ResourceReadError, Resources, Theme, XmlParserSdkView};
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use native_view_client::{
    ConstructorContext, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides, ViewResult,
};
use std::cell::{Cell, RefCell};

pub(crate) const NAME: &str = "com.android.systemui.navigationbar.gestural.NavigationHandle";

pub(super) static CLASS: ViewClass<NavigationHandle> = ViewClass::new();

pub(super) struct NavigationHandle {
    paint: RefCell<Paint>,
    light: Cell<u32>,
    dark: Cell<u32>,
    radius: Cell<f32>,
    bottom: Cell<f32>,
    requires_invalidate: Cell<bool>,
}

pub(crate) fn construct(context: &ConstructorContext, attributes: &XmlParserSdkView)
    -> Result<ViewResult, CallbackFailure> {
    let fields = NavigationHandle {
        paint: RefCell::new(Paint::new(0)?),
        light: Cell::new(0),
        dark: Cell::new(0),
        radius: Cell::new(0.0),
        bottom: Cell::new(0.0),
        requires_invalidate: Cell::new(false),
    };
    let view = View::new_subclass(context, Some(attributes), &NAME.encode_utf16().collect::<Vec<_>>(),
        CLASS.declare::<NavigationHandleCallbacks>(fields, NAME))?;
    let declared = CLASS.borrow(&view)?.ok_or_else(|| class_cast_message(None))?;
    let fields = declared.fields();
    let resources = context.resources()?.ok_or_else(null_pointer_failure)?;
    let base = context.theme()?.ok_or_else(null_pointer_failure)?;
    fields.radius.set(resources.dimension_float(layout_ids::HANDLE_RADIUS)
        .map_err(ResourceReadError::into_callback_failure)?);
    fields.bottom.set(resources.dimension_float(layout_ids::HANDLE_BOTTOM)
        .map_err(ResourceReadError::into_callback_failure)?);
    fields.dark.set(themed_color(&resources, &base, layout_ids::DARK_ICON_THEME, layout_ids::HOME_HANDLE_COLOR)?);
    fields.light.set(themed_color(&resources, &base, layout_ids::LIGHT_ICON_THEME, layout_ids::HOME_HANDLE_COLOR)?);
    fields.paint.borrow_mut().set_anti_alias(true);
    view.view().set_focusable(false)?;
    Ok(view)
}

pub(super) fn themed(resources: &Resources, base: &Theme, attribute: u32) -> Result<Theme, CallbackFailure> {
    let mut style = base.obtain_styled_attributes_null_classified(&[attribute], 0, 0)?;
    let id = style.get_resource_id_classified(0, 0)?;
    style.recycle_classified()?;
    let theme = resources.new_theme()?;
    theme.set_to(Some(base))?;
    if id != 0 {
        theme.apply_style(id as u32, true)?;
    }
    Ok(theme)
}

pub(super) fn color(theme: &Theme, attribute: u32) -> Result<u32, CallbackFailure> {
    let mut array = theme.obtain_styled_attributes_null_classified(&[attribute], 0, 0)?;
    let color = array.get_color(0, 0)? as u32;
    array.recycle_classified()?;
    Ok(color)
}

fn themed_color(resources: &Resources, base: &Theme, style: u32, attribute: u32) -> Result<u32, CallbackFailure> {
    color(&themed(resources, base, style)?, attribute)
}

impl NavigationHandle {
    pub(super) fn set_dark_intensity(&self, view: &View, intensity: f32)
        -> Result<(), CallbackFailure> {
        let color = argb(intensity, self.light.get(), self.dark.get());
        {
            let mut paint = self.paint.borrow_mut();
            if color == paint.color() {
                return Ok(());
            }
            paint.set_color(color);
        }
        if view.visibility()? == 0 && view.alpha()? > 0.0 {
            view.invalidate()
        } else {
            self.requires_invalidate.set(true);
            Ok(())
        }
    }

    pub(super) fn set_alpha(&self, view: &View, alpha: f32) -> Result<(), CallbackFailure> {
        view.set_alpha(alpha)?;
        if alpha > 0.0 && self.requires_invalidate.replace(false) {
            view.invalidate()?;
        }
        Ok(())
    }
}

struct NavigationHandleCallbacks;

impl ViewOverrides<NavigationHandle> for NavigationHandleCallbacks {
    const CALLBACKS: ViewCallbacks<NavigationHandle> = ViewCallbacks {
        on_draw: Some(draw),
        ..ViewCallbacks::INHERITED
    };
}

fn draw(entry: ViewCallback<'_, NavigationHandle>, canvas: &Canvas) -> Result<(), CallbackFailure> {
    let handle = entry.fields();
    let [l, t, r, b] = entry.view().bounds()?;
    let radius = handle.radius.get();
    let height = radius * 2.0;
    let y = b.wrapping_sub(t) as f32 - handle.bottom.get() - height;
    canvas.draw_round_rect(
        Some([0.0, y, r.wrapping_sub(l) as f32, y + height]),
        radius, radius, Some(&handle.paint.borrow()),
    )
}
