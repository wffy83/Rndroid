// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FixedScaleDrawable fields and DrawableWrapper superclass.
//! The same resident Wrapper owns its child; this APP does not duplicate it.
use native_canvas_sdk::Canvas;
use native_drawable_client::{Drawable, DrawableCallbacks, DrawableClass, DrawableOverrides};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};

const LEGACY_ICON_SCALE: f32 = 0.7_f32 * 0.6667_f32;

pub struct FixedScaleDrawable {
    drawable: Drawable,
    fields: Arc<Fields>,
}
struct Fields {
    scale_x: Mutex<f32>,
    scale_y: Mutex<f32>,
}
static CLASS: DrawableClass<Fields> =
    DrawableClass::new("com.android.launcher3.icons.FixedScaleDrawable");

struct Overrides;
impl DrawableOverrides<Fields> for Overrides {
    const CALLBACKS: DrawableCallbacks<Fields> = DrawableCallbacks {
        draw: Some(draw),
        // The original override leaves the inflater's XML cursor unchanged.
        inflate_with_theme: Some(|_, _| Ok(())),
        ..DrawableCallbacks::INHERITED
    };
}

impl FixedScaleDrawable {
    /// The superclass retains the declaring fields shared by MODEL and UI callers.
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        // Java executes super(new ColorDrawable()) before its two assignments.
        let child = native_drawable_client::color_drawable(0)?;
        let fields = Arc::new(Fields { scale_x: Mutex::new(0.), scale_y: Mutex::new(0.) });
        let drawable = Drawable::new_wrapper_subclass(
            Some(&child), CLASS.shared::<Overrides>(fields.clone()),
        )?;
        *lock(&fields.scale_x) = LEGACY_ICON_SCALE;
        *lock(&fields.scale_y) = LEGACY_ICON_SCALE;
        Ok(Arc::new(Self { drawable, fields }))
    }
    pub fn drawable(&self) -> &Drawable { &self.drawable }
    pub fn set_drawable(&self, drawable: Option<&Drawable>) -> Result<(), CallbackFailure> {
        self.drawable.set_wrapped_drawable(drawable)
    }
    /// # Safety
    /// Original caller, preserving virtual intrinsic-size reads and field order.
    pub unsafe fn set_scale(&self, scale: f32) -> Result<(), CallbackFailure> {
        unsafe { set_scale(&self.fields, &self.drawable, scale) }
    }
    /// Original foreground checkcast followed by setDrawable and setScale.
    /// No APP fields escape their same Drawable's active declaring-facet loan.
    /// # Safety
    /// Actual MODEL/graphics caller, retaining the same foreground and source.
    pub unsafe fn configure(drawable: &Drawable, child: Option<&Drawable>, scale: f32)
        -> Result<(), CallbackFailure> {
        CLASS.with(drawable, |fields| {
            let fields = fields.ok_or_else(|| CallbackFailure::new(UnpairedFixedScaleClass))?;
            drawable.set_wrapped_drawable(child)?;
            unsafe { set_scale(fields, drawable, scale) }
        })
    }
}
unsafe fn set_scale(fields: &Fields, drawable: &Drawable, scale: f32) -> Result<(), CallbackFailure> {
        let height = drawable.intrinsic_height()? as f32;
        let width = drawable.intrinsic_width()? as f32;
        *lock(&fields.scale_x) = scale * LEGACY_ICON_SCALE;
        *lock(&fields.scale_y) = scale * LEGACY_ICON_SCALE;
        if height > width && width > 0. {
            *lock(&fields.scale_x) *= width / height;
        } else if width > height && height > 0. {
            *lock(&fields.scale_y) *= height / width;
        }
        Ok(())
}

fn draw(fields: &Fields, receiver: &Drawable, canvas: &Canvas) -> Result<(), CallbackFailure> {
    let saved = canvas.save()?;
    let scale_x = *lock(&fields.scale_x);
    let scale_y = *lock(&fields.scale_y);
    let bounds = receiver.bounds()?;
    let center_x = bounds[0].wrapping_add(bounds[2]) as f32 * 0.5;
    let bounds = receiver.bounds()?;
    let center_y = bounds[1].wrapping_add(bounds[3]) as f32 * 0.5;
    canvas.scale_pivot(scale_x, scale_y, center_x, center_y)?;
    receiver.draw_wrapper_super(canvas)?;
    // The original restores the Canvas after a successful superclass draw.
    canvas.restore_to_count(saved)
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
#[derive(Debug)]
struct UnpairedFixedScaleClass;
impl std::fmt::Display for UnpairedFixedScaleClass {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("NativeBoundary: XML foreground did not supply its original FixedScaleDrawable declaring fields")
    }
}
impl std::error::Error for UnpairedFixedScaleClass {}
