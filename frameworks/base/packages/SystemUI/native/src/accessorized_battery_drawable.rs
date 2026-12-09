// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/battery/AccessorizedBatteryDrawable.kt
// Copyright (C) 2022 The Android Open Source Project

//! AccessorizedBatteryDrawable's original child Drawable and Defender shield.
use native_canvas_sdk::Canvas;
use native_drawable_client::{Drawable, DrawableCallbacks, DrawableClass, DrawableOverrides};
use native_graphics_color_filter_client::ColorFilter;
use native_graphics_matrix_sdk::Matrix;
use native_graphics_paint_client::{Paint, PorterDuffMode, PorterDuffXfermode};
use native_graphics_path_sdk::Path;
use native_handler_runtime::CallbackFailure;
use native_settingslib_themed_battery_drawable::{
    ThemedBatteryDrawable, ResourceValues, HEIGHT, WIDTH, PROTECTION_MIN_STROKE_WIDTH,
};
use native_throwable_sdk::null_pointer_failure;
use std::{cell::{Cell, RefCell}, rc::Rc};

const NAME: &str = "com.android.systemui.battery.AccessorizedBatteryDrawable";
const SHIELD_START: f32 = 8.0;
const SHIELD_TOP: f32 = 10.0;
const SHIELD_STROKE: f32 = 4.0;
const FULL_WIDTH: f32 = SHIELD_START + 10.0;
const FULL_HEIGHT: f32 = SHIELD_TOP + 13.0;

pub(crate) struct AccessorizedBatteryDrawable {
    battery: Rc<ThemedBatteryDrawable>,
    shield: Path,
    scaled_shield: Path,
    matrix: Matrix,
    display_shield: Cell<bool>,
    density: Cell<f32>,
    offset: Cell<[f32; 2]>,
    dual_tone: bool,
    outline: RefCell<Paint>,
    fill: RefCell<Paint>,
}

impl AccessorizedBatteryDrawable {
    pub(crate) unsafe fn new(values: ResourceValues, shield: &[u16])
        -> Result<(Drawable, Rc<Self>), CallbackFailure> {
        let density = values.density;
        let dual_tone = values.dual_tone;
        let (battery_drawable, battery) = unsafe { ThemedBatteryDrawable::new(values) }?;
        let mut outline = Paint::new(1)?;
        outline.set_color(0);
        outline.set_stroke_width(PROTECTION_MIN_STROKE_WIDTH);
        let mode = PorterDuffXfermode::new(Some(PorterDuffMode::SrcIn))?;
        outline.set_xfermode(Some(mode.as_xfermode()))?;
        outline.set_fill_and_stroke_style();
        let mut fill = Paint::new(1)?;
        fill.set_color(0xffff00ff);
        fill.set_dither(true);
        let fields = Rc::new(Self {
            battery,
            shield: Path::from_path_data(Some(shield))?,
            scaled_shield: Path::new()?,
            matrix: Matrix::new()?,
            display_shield: Cell::new(false),
            density: Cell::new(density),
            offset: Cell::new([SHIELD_START, SHIELD_TOP]),
            dual_tone,
            outline: RefCell::new(outline),
            fill: RefCell::new(fill),
        });
        let drawable = Drawable::new_wrapper_subclass(
            Some(&battery_drawable), CLASS.local::<Overrides>(fields.clone()),
        )?;
        Ok((drawable, fields))
    }

    pub(crate) fn set_level(&self, level: i32, plugged_in: bool) {
        self.battery.set_level(level, plugged_in);
    }

    pub(crate) fn set_power_save(&self, enabled: bool) {
        self.battery.set_power_save(enabled);
    }

    pub(crate) fn set_colors(&self, foreground: u32, background: u32, single: u32) {
        self.fill.borrow_mut().set_color(if self.dual_tone { foreground } else { single });
        self.battery.set_colors(foreground, background, single);
    }

    pub(crate) fn set_density(&self, density: f32) {
        self.density.set(density);
    }

    pub(crate) fn set_display_shield(&self, visible: bool) {
        self.display_shield.set(visible);
    }

    pub(crate) fn full_size(main_width: f32, main_height: f32, shield: bool) -> (f32, f32) {
        if shield { (main_width / WIDTH * FULL_WIDTH, main_height / HEIGHT * FULL_HEIGHT) }
        else { (main_width, main_height) }
    }

    fn intrinsic_size(&self) -> (i32, i32) {
        let (width, height) = Self::full_size(WIDTH, HEIGHT, self.display_shield.get());
        ((width * self.density.get()) as i32, (height * self.density.get()) as i32)
    }

    unsafe fn update_bounds(&self, drawable: &Drawable, bounds: [i32; 4]) -> Result<(), CallbackFailure> {
        let [left, top, right, bottom] = bounds;
        if left >= right || top >= bottom { return Ok(()); }
        let (width, height) = (right.wrapping_sub(left), bottom.wrapping_sub(top));
        let shield = self.display_shield.get();
        let (child_width, child_height) = if shield {
            ((WIDTH / FULL_WIDTH * width as f32) as i32, (HEIGHT / FULL_HEIGHT * height as f32) as i32)
        } else { (width, height) };
        if let Some(child) = drawable.wrapped_drawable()? {
            child.set_bounds([left, top, left.wrapping_add(child_width), top.wrapping_add(child_height)])?;
        }
        if shield {
            let x = right as f32 / FULL_WIDTH;
            let y = bottom as f32 / FULL_HEIGHT;
            self.matrix.set_scale(x, y)?;
            self.shield.transform(&self.matrix, Some(&self.scaled_shield))?;
            self.offset.set([x * SHIELD_START, y * SHIELD_TOP]);
            self.outline.borrow_mut().set_stroke_width((x * SHIELD_STROKE).max(PROTECTION_MIN_STROKE_WIDTH));
        }
        Ok(())
    }

    fn draw(&self, drawable: &Drawable, canvas: &Canvas) -> Result<(), CallbackFailure> {
        let saved = canvas.save_empty_layer()?;
        let result = (|| {
            drawable.wrapped_drawable()?.ok_or_else(null_pointer_failure)?.draw(canvas)?;
            if self.display_shield.get() {
                let [x, y] = self.offset.get();
                canvas.translate(x, y)?;
                canvas.draw_path(Some(&self.scaled_shield), Some(&self.outline.borrow()))?;
                canvas.draw_path(Some(&self.scaled_shield), Some(&self.fill.borrow()))?;
            }
            Ok(())
        })();
        result.and(canvas.restore_to_count(saved))
    }
}

static CLASS: DrawableClass<AccessorizedBatteryDrawable> = DrawableClass::new(NAME);

struct Overrides;
impl DrawableOverrides<AccessorizedBatteryDrawable> for Overrides {
    const CALLBACKS: DrawableCallbacks<AccessorizedBatteryDrawable> = DrawableCallbacks {
        draw: Some(|fields, drawable, canvas| fields.draw(drawable, canvas)),
        on_bounds_change: Some(|fields, drawable, l, t, r, b| unsafe { fields.update_bounds(drawable, [l, t, r, b]) }),
        set_alpha: Some(|_, _, _| Ok(())),
        set_color_filter: Some(set_color_filter),
        get_opacity: Some(|_, _| Ok(-1)),
        intrinsic_width: Some(|fields, _| Ok(fields.intrinsic_size().0)),
        intrinsic_height: Some(|fields, _| Ok(fields.intrinsic_size().1)),
        ..DrawableCallbacks::INHERITED
    };
}


fn set_color_filter(fields: &AccessorizedBatteryDrawable, drawable: &Drawable, filter: Option<&ColorFilter>)
    -> Result<(), CallbackFailure> {
    if let Some(child) = drawable.wrapped_drawable()? {
        child.set_color_filter(filter)?;
    }
    fields.fill.borrow_mut().set_color_filter(filter)?;
    Ok(())
}
