// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/statusbar/StatusBarIconView.java
// Copyright (C) 2008 The Android Open Source Project

//! StatusBarIconView's system-icon branch. Its drawing and state live on the
//! original Framework ImageView allocation, with the SystemUI class payload.
use crate::{
    status_bar_content_insets_provider::ids::{ICON_IS_GRAYSCALE, OVERFLOW_DOT_RADIUS,
        STATUS_BAR_DOT_FRAME_SIZE, STATUS_BAR_ICON_SCALE_FACTOR},
    status_bar_window_controller::ids::{NOTIFICATION_SMALL_ICON_SIZE, NOTIFICATION_SMALL_ICON_SIZE_LOW_RAM,
        STATUS_BAR_SYSTEM_ICON_INTRINSIC_SIZE, STATUS_BAR_SYSTEM_ICON_SIZE},
};
use native_bitmap_client::{Bitmap, Config as BitmapConfig};
use native_canvas_sdk::Canvas;
use native_color_state_list_client::ColorStateList;
use native_context_sdk::Context;
use native_drawable_client::{Drawable, DrawableCallbacks, DrawableClass, DrawableOverrides};
use native_graphics_paint_client::Paint;
use native_handler_runtime::CallbackFailure;
use native_icon_sdk::Icon;
use native_image_view_client::{ImageView, ScaleType};
use native_status_bar_icon_sdk::{Fields, StatusBarIcon};
use native_system_resources_client::{ResourceReadError, Resources};
use native_throwable_sdk::{self as throwable, CatchMembership};
use native_view_client::{
    ConstructorContext, OwnedView, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides, ViewResult,
};
use std::{cell::{Cell, RefCell}, rc::Rc};

const NAME: &str = "com.android.systemui.statusbar.StatusBarIconView";
static CLASS: ViewClass<StatusBarIconView> = ViewClass::new();
const TAG: &str = "StatusBarIconView";
const TRACE_TAG_APP: u64 = 1 << 12;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum VisibleState {
    Icon,
    Dot,
    Hidden,
}

/// The exact installed payload of each ordinary status-bar icon child.
/// - icon / owns clone / original descriptor and same Icon/Text / reassignment or View retirement.
/// - slot / owned String / original lifetime of this View.
/// Framework owns the inherited View, Drawable and any escaped View/Canvas leases.
pub struct StatusBarIconView {
    slot: Option<Vec<u16>>,
    blocked: bool,
    icon: RefCell<Option<StatusBarIcon>>,
    icon_scale: Cell<f32>,
    decor_color: Cell<u32>,
    visible_state: Cell<VisibleState>,
    dot_paint: RefCell<Paint>,
}

impl StatusBarIconView {
    pub(super) fn admit(view: ViewResult) -> Result<OwnedView<Self>, CallbackFailure> {
        CLASS.own(view)?.ok_or_else(|| throwable::class_cast_message(None))
    }

    /// Constructs the original status icon child and applies its first descriptor.
    pub(super) fn construct(
        constructor: &ConstructorContext, context: &Context, slot: Option<&[u16]>, blocked: bool,
        icon: &StatusBarIcon,
    ) -> Result<OwnedView<Self>, CallbackFailure> {
        let fields = Self { slot: slot.map(<[u16]>::to_vec), blocked,
            icon: RefCell::new(None), icon_scale: Cell::new(1.0), decor_color: Cell::new(0),
            visible_state: Cell::new(VisibleState::Icon), dot_paint: RefCell::new(Paint::new(1)?) };
        let declaration = CLASS.declare::<IconCallbacks>(fields, NAME);
        let view = Self::admit(ImageView::new_subclass(
            constructor, &NAME.encode_utf16().collect::<Vec<_>>(), declaration)?)?;
        let fields = view.fields();
        ImageView::set_scale_type(view.view(), Some(ScaleType::Center))?;
        fields.update_scale(view.view())?;
        fields.set(view.view(), context, icon)?;
        Ok(view)
    }

    /// Original onDarkChanged applies ImageView tint and decor color to the same child.
    pub(super) fn apply_tint(icon: &OwnedView<Self>, color: u32) -> Result<(), CallbackFailure> {
        let view = icon.view();
        let list = ColorStateList::value_of(color);
        ImageView::set_tint_list(view, Some(&list))?;
        if icon.fields().decor_color.replace(color) != color {
            view.invalidate()?;
        }
        Ok(())
    }

    /// The descriptor's visibility and block flag determine layout membership.
    /// Overflow changes drawing independently of either field.
    pub(super) fn participates_in_layout(&self) -> Result<bool, CallbackFailure> {
        let icon = self.icon.borrow().clone();
        Ok(!self.blocked && icon.as_ref().map(StatusBarIcon::fields).transpose()?
            .is_some_and(|icon| icon.visible))
    }

    pub(super) fn set_visible_state(icon: &OwnedView<Self>, state: VisibleState) -> Result<(), CallbackFailure> {
        if icon.fields().visible_state.replace(state) != state {
            icon.view().invalidate()?;
        }
        Ok(())
    }

    /// Updates the descriptor on this admitted original status icon.
    pub(super) fn set_icon_on(icon: &OwnedView<Self>, context: &Context, value: &StatusBarIcon)
        -> Result<bool, CallbackFailure> {
        icon.fields().set(icon.view(), context, value)
    }

    fn set(&self, view: &View, context: &Context, value: &StatusBarIcon)
        -> Result<bool, CallbackFailure> {
        let old = self.icon.borrow().clone().as_ref().map(StatusBarIcon::fields).transpose()?;
        let incoming = value.fields()?;
        let icon_equals = match old.as_ref() {
            Some(old) => equal_icons(old.icon.as_ref(), incoming.icon.as_ref())?,
            None => false,
        };
        let level_equals = icon_equals && old.as_ref().is_some_and(|old| old.icon_level == incoming.icon_level);
        let visibility_equals = old.as_ref().is_some_and(|old| old.visible == incoming.visible);
        let retired = self.icon.replace(Some(value.copy()?));
        drop(retired);
        let description = incoming.content_description.as_ref().map(|text| text.to_string_value()).transpose()?;
        view.set_content_description(description.as_ref().map(|text| text.as_units()))?;
        if !icon_equals {
            let Some(image) = self.load_drawable(view, context, &incoming)? else { return Ok(false); };
            ImageView::set_drawable(view, Some(&image))?;
            view.set_keyed_tag(ICON_IS_GRAYSCALE as i32, None)?;
            self.update_scale(view)?;
        }
        if !level_equals {
            ImageView::set_level(view, incoming.icon_level)?;
        }
        if !visibility_equals {
            view.set_visibility(if incoming.visible && !self.blocked { 0 } else { 8 })?;
        }
        Ok(true)
    }

    fn load_drawable(&self, view: &View, context: &Context, fields: &Fields)
        -> Result<Option<Drawable>, CallbackFailure> {
        native_trace_client::trace_begin(TRACE_TAG_APP, Some("StatusBarIconView#updateDrawable()"));
        let result = (|| {
            let icon = fields.icon.as_ref().ok_or_else(throwable::null_pointer_failure)?;
            let user = fields.user.as_ref().ok_or_else(throwable::null_pointer_failure)?.identifier()?;
            let image = icon.load_drawable_as_user(context.as_abi(), if user == -1 { 0 } else { user })?;
            let scale = resources(view)?.float(STATUS_BAR_ICON_SCALE_FACTOR)
                .map_err(ResourceReadError::into_callback_failure)?;
            let image = image.map(|image| unsafe { downscale_to_size(view, context, image) }).transpose()?;
            if scale == 1.0 { Ok(image) } else { scaling_wrapper(image.as_ref(), scale).map(Some) }
        })();
        native_trace_client::trace_end(TRACE_TAG_APP);
        let slot = self.slot.as_deref().map_or_else(|| "null".to_owned(), String::from_utf16_lossy);
        match result {
            Ok(None) => {
                native_log_output::warning(native_log_output::MAIN, TAG, &format!("No icon for slot {slot}"));
                Ok(None)
            }
            Err(error) if throwable::has_catch_membership(&error, CatchMembership::OutOfMemory) => {
                native_log_output::warning(native_log_output::MAIN, TAG, &format!("OOM while inflating icon for slot {slot}"));
                Ok(None)
            }
            result => result,
        }
    }

    fn update_scale(&self, view: &View) -> Result<(), CallbackFailure> {
        let resources = resources(view)?;
        let desired = resources.dimension_float(STATUS_BAR_SYSTEM_ICON_SIZE)
            .map_err(ResourceReadError::into_callback_failure)?;
        let intrinsic = ImageView::drawable(view)?.map(|image| image.intrinsic_height()).transpose()?.unwrap_or(0);
        let original_height = if intrinsic == 0 {
            resources.dimension_float(STATUS_BAR_SYSTEM_ICON_INTRINSIC_SIZE)
                .map_err(ResourceReadError::into_callback_failure)?
        } else { intrinsic as f32 };
        self.icon_scale.set(desired / original_height);
        Ok(())
    }
}

unsafe fn downscale_to_size(view: &View, context: &Context, image: Drawable)
    -> Result<Drawable, CallbackFailure> {
    let id = if native_activity_manager_user_sdk::is_low_ram_device_static_original()? {
        NOTIFICATION_SMALL_ICON_SIZE_LOW_RAM
    } else { NOTIFICATION_SMALL_ICON_SIZE };
    let max = resources(view)?.dimension(id).map_err(ResourceReadError::into_callback_failure)?;
    let bitmap = image.bitmap_drawable_bitmap()?;
    let (width, height) = if let Some(bitmap) = bitmap.as_ref() {
        (bitmap.width()?, bitmap.height()?)
    } else {
        (image.intrinsic_width()?, image.intrinsic_height()?)
    };
    if width <= 0 || height <= 0 || width < max && height < max || image.is_stateful()? {
        return Ok(image);
    }
    let class = image.class_name()?;
    let animated = ["AnimationDrawable", "AnimatedImageDrawable", "AnimatedRotateDrawable",
        "AnimatedStateListDrawable", "AnimatedVectorDrawable", "AnimatedVectorDrawable$VectorDrawableAnimatorRT"]
        .iter().any(|name| class.iter().copied().eq("android.graphics.drawable.".encode_utf16().chain(name.encode_utf16())));
    if animated { return Ok(image); }
    let scale = (max as f32 / width as f32).min(max as f32 / height as f32);
    let width = (width as f32 * scale) as i32;
    let height = (height as f32 * scale) as i32;
    if width <= 0 || height <= 0 {
        native_log_output::warning(native_log_output::MAIN, "SysUiDrawableSize", "Invalid resized Drawable dimensions");
        return Ok(image);
    }
    let config = bitmap.as_ref().map(Bitmap::config).transpose()?.flatten().unwrap_or(BitmapConfig::Argb8888);
    let scaled = Bitmap::create(width, height, Some(config))?;
    let canvas = Canvas::with_bitmap(Some(&scaled))?;
    let bounds = image.bounds()?;
    image.set_bounds([0, 0, width, height])?;
    image.draw(&canvas)?;
    image.set_bounds(bounds)?;
    let resources = context.resources_sdk_view()?;
    Drawable::new_bitmap(resources.as_ref(), Some(&scaled))
}

fn resources(view: &View) -> Result<Resources, CallbackFailure> {
    view.resources()?.ok_or_else(throwable::null_pointer_failure)
}

fn equal_icons(old: Option<&Icon>, new: Option<&Icon>) -> Result<bool, CallbackFailure> {
    let (old, new) = match (old, new) {
        (None, None) => return Ok(true),
        (Some(old), Some(new)) => (old, new),
        _ => return Err(throwable::null_pointer_failure()),
    };
    if old.as_reference().as_ptr() == new.as_reference().as_ptr() { return Ok(true); }
    if old.kind()? != new.kind()? || old.kind()? != 2 { return Ok(false); }
    let package = old.resource_package()?.ok_or_else(throwable::null_pointer_failure)?;
    Ok(new.resource_package()?.is_some_and(|value| value == package) && old.resource_id()? == new.resource_id()?)
}

struct IconCallbacks;

impl ViewOverrides<StatusBarIconView> for IconCallbacks {
    const CALLBACKS: ViewCallbacks<StatusBarIconView> = ViewCallbacks {
        on_draw: Some(on_draw),
        ..ViewCallbacks::INHERITED
    };
}

fn on_draw(entry: ViewCallback<'_, StatusBarIconView>, canvas: &Canvas) -> Result<(), CallbackFailure> {
    let fields = entry.fields();
    let view = entry.view();
    let [left, top, right, bottom] = view.bounds()?;
    let center_y = (bottom.wrapping_sub(top) / 2) as f32;
    match fields.visible_state.get() {
        VisibleState::Icon => {
            let scale = fields.icon_scale.get();
            canvas.save()?;
            canvas.scale_pivot(scale, scale, (right.wrapping_sub(left) / 2) as f32, center_y)?;
            ImageView::on_draw_super(view, canvas)?;
            canvas.restore()
        }
        VisibleState::Dot => {
            let resources = resources(view)?;
            let frame = resources.dimension(STATUS_BAR_DOT_FRAME_SIZE)
                .map_err(ResourceReadError::into_callback_failure)?;
            let radius = resources.dimension(OVERFLOW_DOT_RADIUS)
                .map_err(ResourceReadError::into_callback_failure)?;
            let mut paint = fields.dot_paint.borrow_mut();
            paint.set_color(fields.decor_color.get());
            canvas.draw_circle((frame / 2) as f32, center_y, radius as f32, Some(&paint))
        }
        VisibleState::Hidden => Ok(()),
    }
}

static WRAPPER: DrawableClass<f32> = DrawableClass::new("com.android.systemui.statusbar.ScalingDrawableWrapper");

struct ScalingOverrides;
impl DrawableOverrides<f32> for ScalingOverrides {
    const CALLBACKS: DrawableCallbacks<f32> = DrawableCallbacks {
        intrinsic_width: Some(|scale, wrapper| scaled_dimension(*scale, wrapper, Drawable::intrinsic_width)),
        intrinsic_height: Some(|scale, wrapper| scaled_dimension(*scale, wrapper, Drawable::intrinsic_height)),
        ..DrawableCallbacks::INHERITED
    };
}

fn scaling_wrapper(child: Option<&Drawable>, factor: f32) -> Result<Drawable, CallbackFailure> {
    Drawable::new_wrapper_subclass(child, WRAPPER.local::<ScalingOverrides>(Rc::new(factor)))
}

fn scaled_dimension(scale: f32, wrapper: &Drawable,
    dimension: unsafe fn(&Drawable) -> Result<i32, CallbackFailure>) -> Result<i32, CallbackFailure> {
    let value = wrapper.wrapped_drawable()?.map(|child| unsafe { dimension(&child) }).transpose()?.unwrap_or(-1);
    Ok(((value as f32) * scale) as i32)
}
