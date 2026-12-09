// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/scrim/ScrimView.java
// Copyright (C) 2021 The Android Open Source Project

//! The original notification Shade ScrimView and its ScrimDrawable.
use native_application_abi::SourceBinding;
use native_canvas_sdk::Canvas;
use native_drawable_client::class_abi::DrawableValue;
use native_drawable_client::{Drawable, DrawableCallbacks, DrawableClass, DrawableOverrides, DrawableWeak};
use native_graphics_color_filter_client::ColorFilter;
use native_graphics_paint_client::Paint;
use native_graphics_path_sdk::{Direction, Path};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ResourceReadError, XmlParserSdkView};
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use native_value_animator_client::{AnimationListener, ValueAnimator, ValueListener, ValueUpdateAction, ValueUpdateListener};
use native_view_client::{
    ConstructorContext, OwnedView, View, ViewCallback, ViewCallbacks, ViewClass, ViewMember,
    ViewOverrides, ViewResult,
};
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}};

pub(crate) const NAME: &str = "com.android.systemui.scrim.ScrimView";
static CLASS: ViewClass<ScrimView> = ViewClass::new();
const DRAWABLE_NAME: &str = "com.android.systemui.scrim.ScrimDrawable";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct GradientColors {
    pub main: u32,
    pub secondary: u32,
    pub supports_dark_text: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Corners {
    pub enabled: bool,
    pub radius: f32,
    pub bottom_edge_radius: f32,
    pub concave_bottom: bool,
    pub bottom_edge: i32,
}

impl Default for Corners {
    fn default() -> Self {
        Self { enabled: false, radius: 0.0, bottom_edge_radius: -1.0,
            concave_bottom: false, bottom_edge: 0 }
    }
}

struct ScrimDrawable {
    alpha: Cell<i32>,
    color: Cell<u32>,
    color_to: Cell<u32>,
    animation: RefCell<Option<ValueAnimator>>,
    paint: RefCell<Paint>,
    filter: RefCell<Option<ColorFilter>>,
    path: Path,
    corners: Cell<Corners>,
    large_screen: Cell<bool>,
}

impl ScrimDrawable {
    unsafe fn new() -> Result<(Drawable, Rc<Self>), CallbackFailure> {
        let fields = Rc::new(Self {
            alpha: Cell::new(255), color: Cell::new(0), color_to: Cell::new(0),
            animation: RefCell::new(None), paint: RefCell::new(Paint::new(0)?), filter: RefCell::new(None),
            path: Path::new()?, corners: Cell::new(Corners::default()), large_screen: Cell::new(false),
        });
        let drawable = Drawable::new_subclass(DRAWABLE_CLASS.local::<ScrimOverrides>(fields.clone()))?;
        Ok((drawable, fields))
    }

    fn cancel_animation(&self) -> Result<(), CallbackFailure> {
        let current = self.animation.borrow_mut().take();
        if let Some(current) = current {
            if current.is_running()? {
                current.cancel()?;
            }
        }
        Ok(())
    }

    unsafe fn set_color(self: &Rc<Self>, owner: &Drawable, color: u32,
        animate: Option<&SourceBinding>) -> Result<(), CallbackFailure> {
        if self.color_to.get() == color {
            return Ok(());
        }
        self.cancel_animation()?;
        self.color_to.set(color);
        let Some(source) = animate else {
            self.color.set(color);
            return owner.invalidate_self();
        };
        let root = source.rooted().ok_or_else(null_pointer_failure)?;
        let animator = ValueAnimator::of_float_pair(0.0, 1.0)?;
        let interpolation = native_interpolator_client::Interpolator::decelerate(1.0);
        animator.set_interpolator(Some(&interpolation))?;
        animator.set_duration(360)?;
        let animation = Rc::new(ColorAnimation {
            fields: Rc::downgrade(self), drawable: owner.weak_binding()?,
            previous: self.color.get(), color,
        });
        animator.add_update_listener(ValueUpdateListener::local(animation.clone()))?;
        animator.add_listener(ValueListener::local(animation))?;
        animator.start(&root, source)?;
        if animator.is_started()? {
            self.animation.replace(Some(animator));
        }
        Ok(())
    }

    unsafe fn render(&self, owner: &Drawable, canvas: &Canvas) -> Result<(), CallbackFailure> {
        let [left, top, right, mut bottom] = owner.bounds()?.map(|value| value as f32);
        let corners = self.corners.get();
        let mut paint = self.paint.borrow_mut();
        paint.set_color(self.color.get());
        paint.set_alpha(self.alpha.get())?;

        if corners.concave_bottom {
            let y = corners.bottom_edge as f32;
            let edge = y + corners.radius;
            let r = corners.radius;
            self.path.reset()?;
            self.path.add_round_rect_radii([left, y, right, edge],
                Some(&[r, r, r, r, 0.0, 0.0, 0.0, 0.0]), Some(Direction::Clockwise))?;
            canvas.clip_path(&self.path, true)?;
            return canvas.draw_rect([left, top, right, edge], Some(&paint));
        }

        if !corners.enabled || corners.radius <= 0.0 {
            return canvas.draw_rect([left, top, right, bottom], Some(&paint));
        }

        let top_radius = corners.radius;
        let bottom_radius = if corners.bottom_edge_radius == -1.0 {
            corners.radius
        } else {
            if !self.large_screen.get() {
                bottom -= corners.bottom_edge_radius;
            }
            corners.bottom_edge_radius
        };
        if bottom - top <= bottom_radius {
            return Ok(());
        }

        let path = &self.path;
        path.reset()?;
        path.move_to(right, top + top_radius)?;
        path.cubic_to(right, top + top_radius, right, top, right - top_radius, top)?;
        path.line_to(left + top_radius, top)?;
        path.cubic_to(left + top_radius, top, left, top, left, top + top_radius)?;
        path.line_to(left, bottom - bottom_radius)?;
        path.cubic_to(left, bottom - bottom_radius, left, bottom, left + bottom_radius, bottom)?;
        path.line_to(right - bottom_radius, bottom)?;
        path.cubic_to(right - bottom_radius, bottom, right, bottom, right, bottom - bottom_radius)?;
        path.close()?;
        canvas.draw_path(Some(path), Some(&paint))
    }
}

struct ColorAnimation {
    fields: Weak<ScrimDrawable>,
    drawable: DrawableWeak,
    previous: u32,
    color: u32,
}

impl ValueUpdateAction for ColorAnimation {
    fn update(&self, animator: &ValueAnimator) -> Result<(), CallbackFailure> {
        let Some(fields) = self.fields.upgrade() else { return Ok(()); };
        fields.color.set(blend(self.previous, self.color, animator.animated_value()?));
        let drawable = self.drawable.rooted()?;
        drawable.invalidate_self()
    }
}

impl AnimationListener<ValueAnimator> for ColorAnimation {
    fn end(&self, _: &ValueAnimator) -> Result<(), CallbackFailure> {
        if let Some(fields) = self.fields.upgrade() {
            fields.animation.borrow_mut().take();
        }
        Ok(())
    }
}

static DRAWABLE_CLASS: DrawableClass<ScrimDrawable> = DrawableClass::new(DRAWABLE_NAME);

struct ScrimOverrides;
impl DrawableOverrides<ScrimDrawable> for ScrimOverrides {
    const CALLBACKS: DrawableCallbacks<ScrimDrawable> = DrawableCallbacks {
        draw: Some(|fields, drawable, canvas| unsafe { fields.render(drawable, canvas) }),
        set_alpha: Some(set_drawable_alpha),
        get_alpha: Some(|fields, _| Ok(fields.alpha.get())),
        set_color_filter: Some(set_color_filter),
        get_color_filter: Some(|fields, _| Ok(fields.filter.borrow().clone())),
        get_opacity: Some(|_, _| Ok(-3)),
        ..DrawableCallbacks::INHERITED
    };
}

fn set_drawable_alpha(fields: &ScrimDrawable, owner: &Drawable, alpha: i32)
    -> Result<(), CallbackFailure> {
    if fields.alpha.replace(alpha) != alpha {
        owner.invalidate_self()?;
    }
    Ok(())
}

fn set_color_filter(fields: &ScrimDrawable, _: &Drawable, filter: Option<&ColorFilter>)
    -> Result<(), CallbackFailure> {
    fields.paint.borrow_mut().set_color_filter(filter)?;
    let retired = fields.filter.replace(filter.cloned());
    drop(retired);
    Ok(())
}

type Changed = dyn Fn() -> Result<(), CallbackFailure>;

struct ScrimView {
    drawable: Drawable,
    scrim: Rc<ScrimDrawable>,
    alpha: Cell<f32>,
    colors: Cell<GradientColors>,
    tint: Cell<u32>,
    blend_with_main: Cell<bool>,
    drawable_bounds: Cell<Option<[i32; 4]>>,
    changed: RefCell<Option<Weak<Changed>>>,
}

impl ScrimView {
    fn notify(&self) -> Result<(), CallbackFailure> {
        let callback = self.changed.borrow().as_ref().and_then(Weak::upgrade);
        callback.as_ref().map_or(Ok(()), |body| body())
    }

    fn update_color(&self, animate: Option<&SourceBinding>) -> Result<(), CallbackFailure> {
        let tint = self.tint.get();
        let alpha = (tint >> 24) as f32 / 255.0;
        let color = if self.blend_with_main.get() { blend(self.colors.get().main, tint, alpha) } else { tint };
        unsafe { self.scrim.set_color(&self.drawable, color, animate) }?;
        self.notify()
    }
}

fn admit(view: ViewResult) -> Result<OwnedView<ScrimView>, CallbackFailure> {
    CLASS.own(view)?.ok_or_else(|| class_cast_message(None))
}

pub(crate) fn construct(context: &ConstructorContext, attrs: &XmlParserSdkView)
    -> Result<ViewResult, CallbackFailure> {
    let (drawable, scrim) = unsafe { ScrimDrawable::new() }?;
    let fields = ScrimView {
        drawable, scrim, alpha: Cell::new(1.0), colors: Cell::new(GradientColors::default()),
        tint: Cell::new(0), blend_with_main: Cell::new(true), drawable_bounds: Cell::new(None),
        changed: RefCell::new(None),
    };
    let declaration = CLASS.declare::<ScrimCallbacks>(fields, NAME)
        .with_overlapping_rendering(false).with_pointer_events(false);
    let result = admit(View::new_subclass(
        context, Some(attrs), &NAME.encode_utf16().collect::<Vec<_>>(), declaration)?)?;
    let fields = result.fields();
    native_view_client::set_drawable_view_callback(&fields.drawable, Some(result.view()))?;
    fields.update_color(None)?;
    Ok(result.into_result())
}

impl ScrimView {
    fn set_colors(&self, colors: GradientColors, animated: Option<&SourceBinding>)
        -> Result<(), CallbackFailure> {
        if self.colors.replace(colors) == colors {
            return Ok(());
        }
        self.update_color(animated)
    }

    fn set_tint(&self, tint: u32, animated: Option<&SourceBinding>) -> Result<(), CallbackFailure> {
        if self.tint.replace(tint) == tint {
            return Ok(());
        }
        self.update_color(animated)
    }

    fn set_alpha(&self, alpha: f32) -> Result<(), CallbackFailure> {
        if alpha.is_nan() {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"alpha cannot be NaN: NaN".encode_utf16().collect::<Vec<_>>())));
        }
        if self.alpha.replace(alpha) == alpha {
            return Ok(());
        }
        unsafe { self.drawable.set_alpha((255.0 * alpha) as i32) }?;
        self.notify()
    }

    fn set_change_callback(&self, callback: Option<&Rc<Changed>>) {
        drop(self.changed.replace(callback.map(Rc::downgrade)));
    }

    fn set_drawable_bounds(&self, bounds: [f32; 4]) -> Result<(), CallbackFailure> {
        let bounds = bounds.map(|value| value as i32);
        self.drawable_bounds.set(Some(bounds));
        self.drawable.set_bounds(bounds)
    }

    fn set_corners(&self, corners: Corners) -> Result<(), CallbackFailure> {
        self.scrim.corners.set(corners);
        self.drawable.invalidate_self()
    }

    fn retire(&self) -> Result<(), CallbackFailure> {
        drop(self.changed.take());
        self.scrim.cancel_animation()?;
        native_view_client::set_drawable_view_callback(&self.drawable, None)
    }
}

struct ScrimCallbacks;

impl ViewOverrides<ScrimView> for ScrimCallbacks {
    const CALLBACKS: ViewCallbacks<ScrimView> = ViewCallbacks {
        on_draw: Some(on_draw),
        on_layout: Some(on_layout),
        verify_drawable: Some(verify_drawable),
        ..ViewCallbacks::INHERITED
    };
}

fn on_draw(entry: ViewCallback<'_, ScrimView>, canvas: &Canvas) -> Result<(), CallbackFailure> {
    let fields = entry.fields();
    if fields.drawable.alpha()? <= 0 {
        return Ok(());
    }
    let resources = entry.view().resources()?.ok_or_else(null_pointer_failure)?;
    let large = resources.boolean(crate::status_bar_content_insets_provider::ids::USE_LARGE_SCREEN_SHADE_HEADER)
        .map_err(ResourceReadError::into_callback_failure)?;
    fields.scrim.large_screen.set(large);
    fields.drawable.draw(canvas)
}

fn on_layout(entry: ViewCallback<'_, ScrimView>, changed: bool, left: i32, top: i32, right: i32, bottom: i32)
    -> Result<(), CallbackFailure> {
    let fields = entry.fields();
    if let Some(bounds) = fields.drawable_bounds.get() {
        fields.drawable.set_bounds(bounds)?;
    } else if changed {
        fields.drawable.set_bounds([left, top, right, bottom])?;
        entry.view().invalidate()?;
    }
    Ok(())
}

fn verify_drawable(entry: ViewCallback<'_, ScrimView>, candidate: &DrawableValue)
    -> Result<bool, CallbackFailure> {
    let candidate = Drawable::from_callback(candidate);
    Ok(entry.fields().drawable.is_same_instance(&candidate)? || entry.view().verify_drawable_super(&candidate)?)
}

fn blend(a: u32, b: u32, weight: f32) -> u32 {
    let inv = 1.0 - weight;
    let channel = |shift| {
        let a = ((a >> shift) & 255u32) as f32;
        let b = ((b >> shift) & 255u32) as f32;
        ((a * inv + b * weight) as u32 & 255) << shift
    };
    channel(24) | channel(16) | channel(8) | channel(0)
}

/// The three original ScrimController.attachViews inputs, from one Shade hierarchy.
pub(crate) struct ShadeScrims {
    behind: ViewMember<ScrimView>,
    notifications: ViewMember<ScrimView>,
    in_front: ViewMember<ScrimView>,
    source: SourceBinding,
}

#[derive(Clone, Copy)]
pub(crate) enum Layer {
    Behind,
    Notifications,
    InFront,
}

impl ShadeScrims {
    pub(crate) fn from_window(view: &View, source: SourceBinding)
        -> Result<Self, CallbackFailure> {
        use crate::status_bar_content_insets_provider::ids;
        let member = |id| {
            let child = view.find_view_by_id(id as i32)?.ok_or_else(null_pointer_failure)?;
            Ok::<_, CallbackFailure>(admit(child)?.member())
        };
        Ok(Self {
            behind: member(ids::SHADE_SCRIM_BEHIND)?,
            notifications: member(ids::SHADE_SCRIM_NOTIFICATIONS)?,
            in_front: member(ids::SHADE_SCRIM_IN_FRONT)?, source,
        })
    }

    fn get(&self, layer: Layer) -> &ViewMember<ScrimView> {
        match layer {
            Layer::Behind => &self.behind,
            Layer::Notifications => &self.notifications,
            Layer::InFront => &self.in_front,
        }
    }

    /// Publishes the current ScrimController color input into this actual drawable.
    pub(crate) fn set_colors(&self, layer: Layer, colors: GradientColors, animate: bool)
        -> Result<(), CallbackFailure> {
        self.get(layer).acquire_on_owner()?.fields().set_colors(colors, animate.then_some(&self.source))
    }

    /// Original ScrimController.updateScrimColor sets this layer's tint and alpha.
    pub(crate) fn update_color(&self, layer: Layer, alpha: f32, tint: u32)
        -> Result<(), CallbackFailure> {
        let view = self.get(layer).acquire_on_owner()?;
        view.fields().set_tint(tint, None)?;
        view.fields().set_alpha(alpha.clamp(0.0, 1.0))
    }

    pub(crate) fn set_corners(&self, layer: Layer, corners: Corners) -> Result<(), CallbackFailure> {
        self.get(layer).acquire_on_owner()?.fields().set_corners(corners)
    }

    pub(crate) fn set_bounds(&self, layer: Layer, bounds: [f32; 4]) -> Result<(), CallbackFailure> {
        self.get(layer).acquire_on_owner()?.fields().set_drawable_bounds(bounds)
    }

    pub(crate) fn set_change_callback(&self, layer: Layer, callback: Option<&Rc<Changed>>)
        -> Result<(), CallbackFailure> {
        self.get(layer).acquire_on_owner()?.fields().set_change_callback(callback);
        Ok(())
    }

    pub(crate) fn retire(&self) -> Result<(), CallbackFailure> {
        let mut result = Ok(());
        for view in [&self.behind, &self.notifications, &self.in_front] {
            let retired = view.acquire_on_owner().and_then(|view| view.fields().retire());
            result = result.and(retired);
        }
        result
    }
}
