// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SettingsLib/src/com/android/settingslib/graph/ThemedBatteryDrawable.kt
// Copyright (C) 2019 The Android Open Source Project

//! ThemedBatteryDrawable over the original Framework Drawable and shared HWUI Paths.
use native_canvas_sdk::Canvas;
use native_drawable_client::{Drawable, DrawableCallbacks, DrawableClass, DrawableOverrides};
use native_graphics_color_filter_client::ColorFilter;
use native_graphics_matrix_sdk::Matrix;
use native_graphics_paint_client::{Paint, PorterDuffMode, PorterDuffXfermode};
use native_graphics_path_sdk::{Direction, Op, Path};
use native_handler_runtime::CallbackFailure;
use std::{cell::{Cell, RefCell}, rc::Rc};

/// The width of the original resource path coordinate space.
pub const WIDTH: f32 = 12.0;
/// The height of the original resource path coordinate space.
pub const HEIGHT: f32 = 20.0;
/// Minimum protection stroke shared with AccessorizedBatteryDrawable.
pub const PROTECTION_MIN_STROKE_WIDTH: f32 = 6.0;
const CRITICAL_LEVEL: i32 = 20;
const PROTECTION_STROKE_WIDTH: f32 = 3.0;
const NAME: &str = "com.android.settingslib.graph.ThemedBatteryDrawable";

/// Resource values resolved from the concrete consumer's original Context.
pub struct ResourceValues {
    /// Perimeter, error perimeter, fill mask, charging bolt and power-saver plus.
    pub paths: [Vec<u16>; 5],
    /// Ordered original thresholds and their theme-resolved colors.
    pub level_colors: Vec<(i32, u32)>,
    /// Original constructor frame color.
    pub frame_color: u32,
    /// Original saver/critical outline color.
    pub error_color: u32,
    /// Current display metrics used by both intrinsic size getters.
    pub density: f32,
    /// Original config_batterymeterDualTone overlay.
    pub dual_tone: bool,
}

struct Geometry {
    perimeter: Path,
    error_perimeter: Path,
    fill: Path,
    bolt: Path,
    plus: Path,
}

impl Geometry {
    fn parse(paths: &[Vec<u16>; 5]) -> Result<Self, CallbackFailure> {
        Ok(Self {
            perimeter: Path::from_path_data(Some(&paths[0]))?,
            error_perimeter: Path::from_path_data(Some(&paths[1]))?,
            fill: Path::from_path_data(Some(&paths[2]))?,
            bolt: Path::from_path_data(Some(&paths[3]))?,
            plus: Path::from_path_data(Some(&paths[4]))?,
        })
    }

    fn empty() -> Result<Self, CallbackFailure> {
        Ok(Self { perimeter: Path::new()?, error_perimeter: Path::new()?, fill: Path::new()?,
            bolt: Path::new()?, plus: Path::new()? })
    }

    unsafe fn scale_to(&self, matrix: &Matrix, result: &Self) -> Result<(), CallbackFailure> {
        self.perimeter.transform(matrix, Some(&result.perimeter))?;
        self.error_perimeter.transform(matrix, Some(&result.error_perimeter))?;
        self.fill.transform(matrix, Some(&result.fill))?;
        self.bolt.transform(matrix, Some(&result.bolt))?;
        self.plus.transform(matrix, Some(&result.plus))
    }
}

struct Paints {
    fill: Paint,
    error: Paint,
    background: Paint,
    bolt_outline: Paint,
    bolt_protection: Paint,
}

fn paint(color: u32, alpha: i32) -> Result<Paint, CallbackFailure> {
    let mut paint = Paint::new(1)?;
    paint.set_color(color);
    paint.set_alpha(alpha)?;
    paint.set_dither(true);
    paint.set_fill_and_stroke_style();
    Ok(paint)
}

fn set_mode(paint: &mut Paint, mode: PorterDuffMode) -> Result<(), CallbackFailure> {
    let mode = PorterDuffXfermode::new(Some(mode))?;
    paint.set_xfermode(Some(mode.as_xfermode()))?;
    Ok(())
}

impl Paints {
    fn new(frame: u32, error: u32) -> Result<Self, CallbackFailure> {
        let mut bolt_outline = paint(frame, 255)?;
        let mut bolt_protection = paint(0xff000000, 255)?;
        for stroke in [&mut bolt_outline, &mut bolt_protection] {
            stroke.set_stroke_style();
            stroke.set_stroke_width(5.0);
            stroke.set_stroke_miter(5.0);
            stroke.set_round_stroke_join();
        }
        set_mode(&mut bolt_outline, PorterDuffMode::Src)?;
        set_mode(&mut bolt_protection, PorterDuffMode::Clear)?;
        let mut error = paint(error, 255)?;
        set_mode(&mut error, PorterDuffMode::Src)?;
        Ok(Self { fill: paint(frame, 255)?, error, background: paint(frame, 85)?,
            bolt_outline, bolt_protection })
    }
}

/// Actual APP-local state attached to the original resident Drawable.
pub struct ThemedBatteryDrawable {
    paths: Geometry,
    scaled: Geometry,
    matrix: Matrix,
    fill_rect: Cell<[f32; 4]>,
    level_path: Path,
    level_colors: Vec<(i32, u32)>,
    paints: RefCell<Paints>,
    level: Cell<i32>,
    charging: Cell<bool>,
    power_save: Cell<bool>,
    invert_fill_icon: Cell<bool>,
    fill_color: Cell<u32>,
    level_color: Cell<u32>,
    dual_tone: bool,
    density: f32,
}

impl ThemedBatteryDrawable {
    /// Creates the original Drawable and its declaring fields on MAIN.
    /// # Safety
    /// The APP image and graphics owner must remain live through returned field/Drawable use.
    pub unsafe fn new(resources: ResourceValues) -> Result<(Drawable, Rc<Self>), CallbackFailure> {
        let paths = Geometry::parse(&resources.paths)?;
        let fill_rect = paths.fill.bounds()?;
        let fields = Rc::new(Self {
            paths,
            scaled: Geometry::empty()?,
            matrix: Matrix::new()?,
            fill_rect: Cell::new(fill_rect),
            level_path: Path::new()?,
            level_colors: resources.level_colors,
            paints: RefCell::new(Paints::new(resources.frame_color, resources.error_color)?),
            level: Cell::new(0),
            charging: Cell::new(false),
            power_save: Cell::new(false),
            invert_fill_icon: Cell::new(false),
            fill_color: Cell::new(0xffff00ff),
            level_color: Cell::new(0xffff00ff),
            dual_tone: resources.dual_tone,
            density: resources.density,
        });
        let drawable = Drawable::new_subclass(CLASS.local::<Overrides>(fields.clone()))?;
        Ok((drawable, fields))
    }

    /// Updates the level and charging indication before the original Drawable invalidation.
    pub fn set_level(&self, level: i32, plugged_in: bool) {
        self.charging.set(plugged_in);
        if level >= 67 { self.invert_fill_icon.set(true); }
        else if level <= 33 { self.invert_fill_icon.set(false); }
        self.level.set(level);
        self.level_color.set(self.color_for_level());
    }

    /// Updates the power-save state on this original drawable.
    pub fn set_power_save(&self, enabled: bool) {
        self.power_save.set(enabled);
    }

    /// Original dual-tone/single-tone colors before invalidating the same drawable.
    pub fn set_colors(&self, foreground: u32, background: u32, single: u32) {
        let fill = if self.dual_tone { foreground } else { single };
        self.fill_color.set(fill);
        let mut paints = self.paints.borrow_mut();
        paints.fill.set_color(fill);
        paints.bolt_outline.set_color(fill);
        paints.background.set_color(background);
        self.level_color.set(self.color_for_level());
    }

    fn color_for_level(&self) -> u32 {
        if self.charging.get() || self.power_save.get() {
            return self.fill_color.get();
        }
        let mut color = 0;
        for (index, &(threshold, candidate)) in self.level_colors.iter().enumerate() {
            color = candidate;
            if self.level.get() <= threshold {
                return if index + 1 == self.level_colors.len() { self.fill_color.get() } else { color };
            }
        }
        color
    }

    unsafe fn update_bounds(&self, bounds: [i32; 4]) -> Result<(), CallbackFailure> {
        let [left, top, right, bottom] = bounds;
        let (x, y) = if left >= right || top >= bottom { (1.0, 1.0) }
            else { (right as f32 / WIDTH, bottom as f32 / HEIGHT) };
        self.matrix.set_scale(x, y)?;
        self.paths.scale_to(&self.matrix, &self.scaled)?;
        self.fill_rect.set(self.scaled.fill.bounds()?);
        let stroke = (right as f32 / WIDTH * PROTECTION_STROKE_WIDTH).max(PROTECTION_MIN_STROKE_WIDTH);
        let mut paints = self.paints.borrow_mut();
        paints.bolt_outline.set_stroke_width(stroke);
        paints.bolt_protection.set_stroke_width(stroke);
        Ok(())
    }

    unsafe fn draw(&self, canvas: &Canvas, bounds: [i32; 4]) -> Result<(), CallbackFailure> {
        let level = self.level.get();
        let fraction = level as f32 / 100.0;
        let mut rect = self.fill_rect.get();
        if level < 95 {
            rect[1] += (rect[3] - rect[1]) * (1.0 - fraction);
        }
        rect[1] = rect[1].floor();
        self.level_path.reset()?;
        self.level_path.add_rect(rect, Some(Direction::CounterClockwise))?;
        let combined = Path::copy_of(Some(&self.scaled.perimeter))?;
        if !self.dual_tone {
            combined.op(Some(&self.level_path), Some(Op::Union))?;
        }

        let mut paints = self.paints.borrow_mut();
        paints.fill.set_color(self.level_color.get());
        if self.charging.get() {
            combined.op(Some(&self.scaled.bolt), Some(Op::Difference))?;
            if !self.invert_fill_icon.get() {
                canvas.draw_path(Some(&self.scaled.bolt), Some(&paints.fill))?;
            }
        }
        if self.dual_tone {
            canvas.draw_path(Some(&combined), Some(&paints.background))?;
            canvas.save()?;
            let [_, top, right, bottom] = bounds;
            canvas.clip_rect_f32([0.0, bottom as f32 - bottom.wrapping_sub(top) as f32 * fraction,
                right as f32, bottom as f32])?;
            canvas.draw_path(Some(&combined), Some(&paints.fill))?;
            canvas.restore()?;
        } else {
            paints.fill.set_color(self.fill_color.get());
            canvas.draw_path(Some(&combined), Some(&paints.fill))?;
            paints.fill.set_color(self.level_color.get());
            if level <= CRITICAL_LEVEL && !self.charging.get() {
                canvas.save()?;
                canvas.clip_path(&self.scaled.fill, false)?;
                canvas.draw_path(Some(&self.level_path), Some(&paints.fill))?;
                canvas.restore()?;
            }
        }
        if self.charging.get() {
            canvas.clip_path(&self.scaled.bolt, true)?;
            let protection = if self.invert_fill_icon.get() { &paints.bolt_outline } else { &paints.bolt_protection };
            canvas.draw_path(Some(&self.scaled.bolt), Some(protection))?;
        } else if self.power_save.get() {
            canvas.draw_path(Some(&self.level_path), Some(&paints.error))?;
            paints.fill.set_color(self.fill_color.get());
            canvas.draw_path(Some(&self.scaled.plus), Some(&paints.fill))?;
        }
        Ok(())
    }
}

static CLASS: DrawableClass<ThemedBatteryDrawable> = DrawableClass::new(NAME);

struct Overrides;
impl DrawableOverrides<ThemedBatteryDrawable> for Overrides {
    const CALLBACKS: DrawableCallbacks<ThemedBatteryDrawable> = DrawableCallbacks {
        draw: Some(draw),
        on_bounds_change: Some(|fields, _, l, t, r, b| unsafe { fields.update_bounds([l, t, r, b]) }),
        set_alpha: Some(|_, _, _| Ok(())),
        set_color_filter: Some(set_color_filter),
        get_opacity: Some(|_, _| Ok(-1)),
        intrinsic_width: Some(|fields, _| Ok((WIDTH * fields.density) as i32)),
        intrinsic_height: Some(|fields, _| Ok((HEIGHT * fields.density) as i32)),
        ..DrawableCallbacks::INHERITED
    };
}


fn draw(fields: &ThemedBatteryDrawable, drawable: &Drawable, canvas: &Canvas) -> Result<(), CallbackFailure> {
    let bounds = drawable.bounds()?;
    let saved = canvas.save_empty_layer()?;
    let result = unsafe { fields.draw(canvas, bounds) };
    let restored = canvas.restore_to_count(saved);
    result.and(restored)
}

fn set_color_filter(fields: &ThemedBatteryDrawable, _: &Drawable, filter: Option<&ColorFilter>)
    -> Result<(), CallbackFailure> {
    let mut paints = fields.paints.borrow_mut();
    paints.fill.set_color_filter(filter)?;
    paints.bolt_outline.set_color_filter(filter)?;
    paints.background.set_color_filter(filter)?;
    Ok(())
}
