// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/navigationbar/buttons/KeyButtonDrawable.java
// Copyright (C) 2020 The Android Open Source Project

//! Original KeyButtonDrawable state for the stock navigation icons.
use crate::{dark_icon_dispatcher::argb, navigation_bar::layout_ids as ids, navigation_handle};
use native_bitmap_client::{Bitmap, Config};
use native_canvas_sdk::Canvas;
use native_drawable_client::{ConstantState, Drawable, DrawableCallbacks, DrawableClass, DrawableOverrides};
use native_graphics_color_filter_client::ColorFilter;
use native_graphics_paint_client::{Blur, BlurMaskFilter, Paint};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ResourceReadError, Resources, Theme};
use native_throwable_sdk::null_pointer_failure;
use std::{cell::{Cell, RefCell}, rc::Rc};

const NAME: &str = "com.android.systemui.navigationbar.buttons.KeyButtonDrawable";
const SRC_ATOP: i32 = 9;
const ICON_PAINT_FLAGS: u32 = 0x03; // ANTI_ALIAS_FLAG | FILTER_BITMAP_FLAG

pub(crate) struct KeyButtonDrawable {
    drawable: Drawable,
    fields: Rc<Fields>,
}

struct Fields {
    child: ConstantState,
    size: [i32; 2],
    color: [u32; 2],
    flip: bool,
    shadow_offset: [i32; 2],
    shadow_radius: i32,
    shadow_color: u32,
    icon_paint: RefCell<Paint>,
    shadow_paint: RefCell<Paint>,
    cache: RefCell<Option<Cache>>,
    alpha: Cell<i32>,
    intensity: Cell<f32>,
    degrees: Cell<f32>,
    translation_y: Cell<f32>,
}

#[derive(Clone)]
struct Cache {
    hardware: bool,
    icon: Option<Bitmap>,
    shadow: Option<Bitmap>,
}

impl KeyButtonDrawable {
    pub(crate) unsafe fn new(resources: &Resources, light: &Theme, dark: &Theme, id: u32, shadow: bool)
        -> Result<Self, CallbackFailure> {
        let child = resources.drawable_for_density(id, 0, Some(light))?.ok_or_else(null_pointer_failure)?;
        let child_state = child.constant_state()?.ok_or_else(null_pointer_failure)?;
        let flip = resources.configuration()?.layout_direction()? == 1 && child.is_auto_mirrored()?;
        let px = |id| resources.dimension(id).map_err(ResourceReadError::into_callback_failure);
        let (shadow_offset, shadow_radius, shadow_color) = if shadow {
            ([px(ids::SHADOW_X)?, px(ids::SHADOW_Y)?], px(ids::SHADOW_RADIUS)?,
                resources.color_with_theme(ids::SHADOW_COLOR, Some(light))
                    .map_err(ResourceReadError::into_callback_failure)?)
        } else {
            ([0; 2], 0, 0)
        };
        let inset = shadow_offset.map(|offset| shadow_radius.wrapping_add(offset.wrapping_abs()));
        let size = [
            child.intrinsic_width()?.wrapping_add(inset[0].wrapping_mul(2)),
            child.intrinsic_height()?.wrapping_add(inset[1].wrapping_mul(2)),
        ];
        let mut shadow_paint = Paint::new(ICON_PAINT_FLAGS)?;
        let filter = ColorFilter::new_porter_duff(shadow_color, SRC_ATOP)?;
        shadow_paint.set_color_filter(Some(&filter))?;
        let fields = Rc::new(Fields {
            child: child_state,
            size,
            color: [navigation_handle::color(light, ids::SINGLE_TONE_COLOR)?,
                navigation_handle::color(dark, ids::SINGLE_TONE_COLOR)?],
            flip, shadow_offset, shadow_radius, shadow_color,
            icon_paint: RefCell::new(Paint::new(ICON_PAINT_FLAGS)?),
            shadow_paint: RefCell::new(shadow_paint),
            cache: RefCell::new(None),
            alpha: Cell::new(255),
            intensity: Cell::new(0.0),
            degrees: Cell::new(0.0),
            translation_y: Cell::new(0.0),
        });
        let drawable = Drawable::new_subclass(CLASS.local::<Overrides>(fields.clone()))?;
        let icon = Self { drawable, fields };
        icon.set_dark_intensity(0.0)?;
        Ok(icon)
    }

    pub(crate) fn drawable(&self) -> &Drawable {
        &self.drawable
    }

    pub(crate) fn set_dark_intensity(&self, intensity: f32) -> Result<(), CallbackFailure> {
        let fields = &self.fields;
        fields.intensity.set(intensity);
        let [light, dark] = fields.color;
        fields.update_shadow_alpha()?;
        let filter = ColorFilter::new_porter_duff(argb(intensity, light, dark), SRC_ATOP)?;
        // The Rc fields keep this declaring Drawable on its creating UI thread.
        self.drawable.set_color_filter(Some(&filter))
    }

    pub(crate) fn orient(&self, degrees: f32, translation_y: f32) -> Result<(), CallbackFailure> {
        let degrees_changed = self.fields.degrees.replace(degrees) != degrees;
        let translation_changed = self.fields.translation_y.replace(translation_y) != translation_y;
        if degrees_changed || translation_changed {
            self.drawable.invalidate_self()?;
        }
        Ok(())
    }
}

impl Fields {
    fn update_shadow_alpha(&self) -> Result<(), CallbackFailure> {
        let alpha = (self.shadow_color >> 24) as f32 * (self.alpha.get() as f32 / 255.0)
            * (1.0 - self.intensity.get());
        self.shadow_paint.borrow_mut().set_alpha((alpha + 0.5).floor() as i32)
    }

    unsafe fn rasterize(&self, shadow: bool, hardware: bool) -> Result<Option<Bitmap>, CallbackFailure> {
        let [width, height] = self.size;
        let bitmap = Bitmap::create(width, height, Some(Config::Argb8888))?;
        let canvas = Canvas::with_bitmap(Some(&bitmap))?;
        let child = self.child.new_drawable(None)?.mutate()?;
        let [x, y] = self.shadow_offset.map(|offset| self.shadow_radius.wrapping_add(offset.wrapping_abs()));
        child.set_bounds([x, y, width.wrapping_sub(x), height.wrapping_sub(y)])?;
        let saved = canvas.save()?;
        let drawn = (|| {
            if self.flip {
                canvas.scale_pivot(-1.0, 1.0, width as f32 * 0.5, height as f32 * 0.5)?;
            }
            child.draw(&canvas)
        })();
        drawn.and(canvas.restore_to_count(saved))?;
        if shadow {
            let mut paint = Paint::new(ICON_PAINT_FLAGS)?;
            let blur = BlurMaskFilter::new(self.shadow_radius as f32, Some(Blur::Normal))?;
            paint.set_mask_filter(Some(blur.as_mask_filter()))?;
            let mut offsets = [0; 2];
            let alpha = bitmap.extract_alpha(Some(&paint), Some(&mut offsets))?;
            paint.set_mask_filter(None)?;
            bitmap.erase_color(0)?;
            canvas.draw_bitmap(Some(&alpha), offsets[0] as f32, offsets[1] as f32, Some(&paint))?;
        }
        if hardware {
            bitmap.copy(Some(Config::Hardware), false)
        } else {
            Ok(Some(bitmap))
        }
    }

    unsafe fn cached_bitmaps(&self, canvas: &Canvas) -> Result<Cache, CallbackFailure> {
        let hardware = canvas.is_hardware_accelerated()?;
        let cache = self.cache.borrow().clone();
        let matches = cache.as_ref().filter(|cache| cache.hardware == hardware);
        let icon = match matches.and_then(|cache| cache.icon.clone()) {
            Some(icon) => Some(icon),
            None => unsafe { self.rasterize(false, hardware) }?,
        };
        let shadow = if self.shadow_radius > 0 {
            match matches.and_then(|cache| cache.shadow.clone()) {
                Some(shadow) => Some(shadow),
                None => unsafe { self.rasterize(true, hardware) }?,
            }
        } else {
            None
        };
        let fresh = Cache { hardware, icon, shadow };
        let retired = self.cache.replace(Some(fresh.clone()));
        drop(retired);
        Ok(fresh)
    }

    unsafe fn draw(&self, drawable: &Drawable, canvas: &Canvas) -> Result<(), CallbackFailure> {
        let bounds = drawable.bounds()?;
        if bounds[0] >= bounds[2] || bounds[1] >= bounds[3] {
            return Ok(());
        }
        let cache = unsafe { self.cached_bitmaps(canvas) }?;
        let translation = self.translation_y.get();
        let degrees = self.degrees.get();
        let saved = canvas.save()?;
        let drawn = (|| {
            canvas.translate(0.0, translation)?;
            canvas.rotate_pivot(degrees, (self.size[0] / 2) as f32, (self.size[1] / 2) as f32)?;
            if self.shadow_radius > 0 {
                let (sin, cos) = degrees.to_radians().sin_cos();
                let [x, y] = self.shadow_offset.map(|value| value as f32);
                let offset_x = sin * y + cos * x;
                let offset_y = cos * y - sin * x - translation;
                canvas.draw_bitmap(cache.shadow.as_ref(), offset_x, offset_y, Some(&self.shadow_paint.borrow()))?;
            }
            canvas.draw_bitmap_rect(cache.icon.as_ref(), None, Some(bounds.map(|value| value as f32)),
                Some(&self.icon_paint.borrow()))
        })();
        drawn.and(canvas.restore_to_count(saved))
    }
}

static CLASS: DrawableClass<Fields> = DrawableClass::new(NAME);

struct Overrides;
impl DrawableOverrides<Fields> for Overrides {
    const CALLBACKS: DrawableCallbacks<Fields> = DrawableCallbacks {
        draw: Some(|fields, drawable, canvas| unsafe { fields.draw(drawable, canvas) }),
        set_alpha: Some(set_alpha),
        get_alpha: Some(|fields, _| Ok(fields.alpha.get())),
        set_color_filter: Some(set_color_filter),
        get_opacity: Some(|_, _| Ok(-3)), // PixelFormat.TRANSLUCENT
        intrinsic_width: Some(|fields, _| Ok(fields.size[0])),
        intrinsic_height: Some(|fields, _| Ok(fields.size[1])),
        ..DrawableCallbacks::INHERITED
    };
}


fn set_alpha(fields: &Fields, drawable: &Drawable, alpha: i32) -> Result<(), CallbackFailure> {
    fields.alpha.set(alpha);
    fields.icon_paint.borrow_mut().set_alpha(alpha)?;
    fields.update_shadow_alpha()?;
    drawable.invalidate_self()
}

fn set_color_filter(fields: &Fields, drawable: &Drawable, filter: Option<&ColorFilter>)
    -> Result<(), CallbackFailure> {
    fields.icon_paint.borrow_mut().set_color_filter(filter)?;
    drawable.invalidate_self()
}
