// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FastScrollThumbDrawable: same Path, shared class Matrix and SAME
//! scrollbar Paint. No APP geometry engine or copied Paint state.
use native_drawable_client::{Drawable, DrawableCallbacks, DrawableClass, DrawableOverrides};
use native_canvas_sdk::Canvas;
use native_outline_client::Outline;
use native_graphics_matrix_sdk::Matrix;
use native_graphics_path_sdk::{Path,Direction};
use native_graphics_paint_client::Paint;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::{cell::RefCell,rc::Rc};

pub struct ClassFields{matrix:OnceCell<Matrix>}
impl ClassFields{
    pub fn new()->Self{Self{matrix:OnceCell::new()}}
    fn matrix(&self)->Result<Matrix,CallbackFailure>{self.matrix.get_or_try_init(Matrix::new).cloned()}
}
struct Fields{path:Path,paint:Rc<RefCell<Paint>>,rtl:bool,matrix:Matrix}
static CLASS: DrawableClass<Fields> =
    DrawableClass::new("com.android.launcher3.graphics.FastScrollThumbDrawable");

struct Overrides;
impl DrawableOverrides<Fields> for Overrides {
    const CALLBACKS: DrawableCallbacks<Fields> = DrawableCallbacks {
        on_bounds_change: Some(bounds),
        draw: Some(draw),
        set_alpha: Some(|_, _, _| Ok(())),
        set_color_filter: Some(|_, _, _| Ok(())),
        get_opacity: Some(|_, _| Ok(-3)),
        get_outline: Some(outline),
        ..DrawableCallbacks::INHERITED
    };
}

pub fn new(paint: Rc<RefCell<Paint>>, rtl: bool) -> Result<Drawable, CallbackFailure> {
    let matrix = crate::image::class_fields()?.fast_scroll_thumb_fields.matrix()?;
    let fields = Rc::new(Fields { path: Path::new()?, paint, rtl, matrix });
    Drawable::new_subclass(CLASS.local::<Overrides>(fields))
}

fn bounds(this: &Fields, _: &Drawable, left: i32, top: i32, right: i32, bottom: i32)
    -> Result<(), CallbackFailure> {
    this.path.reset()?;
    let radius = bottom.wrapping_sub(top) as f32 * 0.5;
    let diameter = 2.0 * radius;
    let small = radius / 5.0;
    this.path.add_round_rect_radii(
        [left as f32, top as f32, left as f32 + diameter, top as f32 + diameter],
        Some(&[radius, radius, radius, radius, small, small, radius, radius]),
        Some(Direction::CounterClockwise),
    )?;
    this.matrix.set_rotate(-45.0, left as f32 + radius, top as f32 + radius)?;
    if this.rtl {
        let width = right.wrapping_sub(left) as f32;
        this.matrix.post_translate(width, 0.0)?;
        this.matrix.post_scale(-1.0, 1.0, width, 0.0)?;
    }
    this.path.transform(&this.matrix, None)
}

fn draw(this: &Fields, _: &Drawable, canvas: &Canvas) -> Result<(), CallbackFailure> {
    canvas.draw_path(Some(&this.path), Some(&this.paint.borrow()))
}

fn outline(this: &Fields, _: &Drawable, outline: Option<&Outline>) -> Result<(), CallbackFailure> {
    if this.path.is_convex()? {
        let outline = outline.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { outline.set_convex_path(Some(&this.path)) }?;
    }
    Ok(())
}
