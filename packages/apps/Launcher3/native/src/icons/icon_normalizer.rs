// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IconNormalizer's original per-instance scratch arrays and convex-hull scan.
//! All raster/Path/Matrix/Region operations use their original shared owners;
//! the APP only keeps the original iconloaderlib algorithm and synchronization.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_bitmap_client::{Bitmap, Config};
use native_canvas_sdk::{Canvas, RasterCanvas};
use native_context_sdk::Context;
use native_drawable_client::Drawable;
use native_graphics_matrix_sdk::Matrix;
use native_graphics_paint_client::{Paint, PorterDuffMode, PorterDuffXfermode};
use native_graphics_path_sdk::Path;
use native_graphics_region_sdk::{Region, RegionIterator};
use native_handler_runtime::CallbackFailure;
use std::sync::{Mutex, MutexGuard};

const MAX_SQUARE_AREA_FACTOR: f32 = 375.0 / 576.0;
const MAX_CIRCLE_AREA_FACTOR: f32 = 380.0 / 576.0;
const CIRCLE_AREA_BY_RECT: f32 = std::f64::consts::PI as f32 / 4.0;
const LINEAR_SCALE_SLOPE: f32 = (MAX_CIRCLE_AREA_FACTOR - MAX_SQUARE_AREA_FACTOR)
    / (1.0 - CIRCLE_AREA_BY_RECT);
const MIN_VISIBLE_ALPHA: u8 = 40;
pub const ICON_VISIBLE_AREA_FACTOR: f32 = 0.92;

pub struct IconNormalizer {
    max_size: i32,
    bitmap: Bitmap,
    canvas: RasterCanvas,
    shape_detection: bool,
    fields: Mutex<Fields>,
}
struct Fields {
    pixels: Vec<u8>,
    left_border: Vec<f32>,
    right_border: Vec<f32>,
    bounds: [i32; 4],
    adaptive_bounds: [f32; 4],
    adaptive_scale: f32,
    mask_paint: Paint,
    outline_paint: Paint,
    shape_path: Path,
    matrix: Matrix,
}
impl IconNormalizer {
    pub fn new(context: &Context, icon_bitmap_size: i32, shape_detection: bool)
        -> Result<Self, CallbackFailure> {
        let max_size = icon_bitmap_size.wrapping_mul(2);
        let bitmap = Bitmap::create(max_size, max_size, Some(Config::Alpha8))?;
        let canvas = RasterCanvas::with_bitmap(Some(&bitmap))?;
        let length = max_size.wrapping_mul(max_size);
        if length < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(
                Some(&length.to_string().to_utf16_vec())));
        }
        let pixels = vec![0; length as usize];
        let left_border = vec![0.; max_size as usize];
        let right_border = vec![0.; max_size as usize];
        let bounds = [0; 4];
        let adaptive_bounds = [0.; 4];
        let mut mask_paint = Paint::new(0)?;
        mask_paint.set_color(0xffff_0000);
        // A new Paint has its original FILL style already. Setting it here is
        // nevertheless the original explicit setStyle call, not a cached guess.
        mask_paint.set_fill_style();
        mask_paint.set_xfermode(Some(PorterDuffXfermode::new(Some(PorterDuffMode::Xor))?
            .as_xfermode()))?;
        let mut outline_paint = Paint::new(0)?;
        let density = context.context_resources()
            .map_err(|cause| cause.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .display_metrics()?.density();
        outline_paint.set_stroke_width(2. * density);
        outline_paint.set_stroke_style();
        outline_paint.set_color(0xff00_0000);
        outline_paint.set_xfermode(Some(PorterDuffXfermode::new(Some(PorterDuffMode::Clear))?
            .as_xfermode()))?;
        let shape_path = Path::new()?;
        let matrix = Matrix::new()?;
        Ok(Self { max_size, bitmap, canvas, shape_detection,
            fields: Mutex::new(Fields { pixels, left_border, right_border, bounds,
                adaptive_bounds, adaptive_scale: 0., mask_paint, outline_paint,
                shape_path, matrix }) })
    }

    /// Original synchronized getScale. In particular, declared Drawable calls
    /// run under the original monitor but NEVER under a Rust fields borrow.
    /// # Safety
    /// The original Drawable and all its declaring fields remain live on the
    /// actual graphics owner for this call; this method introduces no main hop.
    pub unsafe fn scale(&self, drawable: &Drawable, out_bounds: Option<&mut [f32; 4]>,
        path: Option<&Path>, out_mask_shape: Option<&mut [bool]>)
        -> Result<f32, CallbackFailure> {
        self.canvas.with_canvas(|canvas| unsafe {
            self.scale_on_canvas(canvas, drawable, out_bounds, path, out_mask_shape)
        })
    }

    unsafe fn scale_on_canvas(&self, canvas: &Canvas, drawable: &Drawable,
        mut out_bounds: Option<&mut [f32; 4]>, path: Option<&Path>, mut out_mask_shape: Option<&mut [bool]>)
        -> Result<f32, CallbackFailure> {
        if drawable.is_adaptive()? {
            if lock(&self.fields).adaptive_scale == 0. {
                // The helper writes mAdaptiveIconBounds BEFORE restoring the
                // Drawable bounds, just like the original out RectF assignment.
                // A restore callback/failure therefore sees that same prefix.
                let scale = unsafe { normalize_adaptive_icon(drawable, self.max_size, |bounds| {
                    lock(&self.fields).adaptive_bounds = bounds;
                }) }?;
                lock(&self.fields).adaptive_scale = scale;
            }
            if let Some(output) = out_bounds.as_mut() {
                **output = lock(&self.fields).adaptive_bounds;
            }
            return Ok(lock(&self.fields).adaptive_scale);
        }
        let mut width = drawable.intrinsic_width()?;
        let mut height = drawable.intrinsic_height()?;
        if width <= 0 || height <= 0 {
            if width <= 0 || width > self.max_size { width = self.max_size; }
            if height <= 0 || height > self.max_size { height = self.max_size; }
        } else if width > self.max_size || height > self.max_size {
            let max = width.max(height);
            width = self.max_size.wrapping_mul(width) / max;
            height = self.max_size.wrapping_mul(height) / max;
        }
        self.bitmap.erase_color(0)?;
        drawable.set_bounds([0, 0, width, height])?;
        drawable.draw(canvas)?;
        self.read_pixels()?;

        let mut top_y = -1;
        let mut bottom_y = -1;
        let mut left_x = self.max_size.wrapping_add(1);
        let mut right_x = -1;
        {
            let mut fields = lock(&self.fields);
            let mut index = 0usize;
            let row_size_diff = self.max_size - width;
            for y in 0..height {
                let mut first_x = -1;
                let mut last_x = -1;
                for x in 0..width {
                    if fields.pixels[index] > MIN_VISIBLE_ALPHA {
                        if first_x == -1 { first_x = x; }
                        last_x = x;
                    }
                    index += 1;
                }
                index += row_size_diff as usize;
                fields.left_border[y as usize] = first_x as f32;
                fields.right_border[y as usize] = last_x as f32;
                if first_x != -1 {
                    bottom_y = y;
                    if top_y == -1 { top_y = y; }
                    left_x = left_x.min(first_x);
                    right_x = right_x.max(last_x);
                }
            }
        }
        if top_y == -1 || right_x == -1 { return Ok(1.); }
        let area = {
            let mut fields = lock(&self.fields);
            convert_to_convex_array(&mut fields.left_border, 1, top_y, bottom_y);
            convert_to_convex_array(&mut fields.right_border, -1, top_y, bottom_y);
            let mut area = 0.;
            for y in 0..height as usize {
                if fields.left_border[y] <= -1. { continue; }
                area += fields.right_border[y] - fields.left_border[y] + 1.;
            }
            fields.bounds = [left_x, top_y, right_x, bottom_y];
            area
        };
        if let Some(output) = out_bounds.as_mut() {
            **output = [left_x as f32 / width as f32, top_y as f32 / height as f32,
                1. - right_x as f32 / width as f32, 1. - bottom_y as f32 / height as f32];
        }
        if let Some(output) = out_mask_shape.as_mut() {
            if self.shape_detection && !output.is_empty() {
                output[0] = unsafe { self.is_shape(canvas, path) }?;
            }
        }
        let rectangle_area = bottom_y.wrapping_add(1).wrapping_sub(top_y)
            .wrapping_mul(right_x.wrapping_add(1).wrapping_sub(left_x));
        Ok(area_scale(area, rectangle_area as f32, width.wrapping_mul(height) as f32))
    }

    fn read_pixels(&self) -> Result<(), CallbackFailure> {
        let mut fields = lock(&self.fields);
        // The same original array is borrowed mutably until copy RETURN; it is
        // not cloned into a second bitmap/array and no APP callback can occur in
        // this original concrete Bitmap copy-to-HeapByteBuffer call.
        let mut buffer = native_byte_buffer_sdk::WritableByteBuffer::wrap(Some(&mut fields.pixels))?;
        self.bitmap.copy_pixels_to_buffer(Some(&mut buffer))?;
        drop(buffer);
        Ok(())
    }
    unsafe fn is_shape(&self, canvas: &Canvas, path: Option<&Path>) -> Result<bool, CallbackFailure> {
        let bounds = lock(&self.fields).bounds;
        let width = bounds[2].wrapping_sub(bounds[0]);
        let height = bounds[3].wrapping_sub(bounds[1]);
        let ratio = width as f32 / height as f32;
        if native_java_math_sdk::abs_float(ratio - 1.) > 0.05 { return Ok(false); }
        {
            let fields = lock(&self.fields);
            fields.matrix.reset()?;
            fields.matrix.set_scale(width as f32, height as f32)?;
            fields.matrix.post_translate(bounds[0] as f32, bounds[1] as f32)?;
            // Null is dereferenced at the original transform point, after the
            // matrix prefix, not prevalidated at getScale entry.
            path.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .transform(&fields.matrix, Some(&fields.shape_path))?;
            canvas.draw_path(Some(&fields.shape_path), Some(&fields.mask_paint))?;
            canvas.draw_path(Some(&fields.shape_path), Some(&fields.outline_paint))?;
        }
        self.read_pixels()?;
        let fields = lock(&self.fields);
        let bounds = fields.bounds;
        let mut index = bounds[1].wrapping_mul(self.max_size) as usize;
        let row_size_diff = self.max_size - bounds[2];
        let mut sum = 0i32;
        for _y in bounds[1]..bounds[3] {
            index += bounds[0] as usize;
            for _x in bounds[0]..bounds[2] {
                if fields.pixels[index] > MIN_VISIBLE_ALPHA { sum = sum.wrapping_add(1); }
                index += 1;
            }
            index += row_size_diff as usize;
        }
        let area = bounds[2].wrapping_sub(bounds[0])
            .wrapping_mul(bounds[3].wrapping_sub(bounds[1]));
        Ok(sum as f32 / (area as f32) < 0.005)
    }
}

/// Original static normalizeAdaptiveIcon, including its actual Region scan and
/// its non-finally bounds restoration. A failing draw/getMask/Region operation
/// does not synthesize a restore absent from the Java control flow.
pub(crate) unsafe fn normalize_adaptive_icon(drawable: &Drawable, size: i32,
    mut set_bounds: impl FnMut([f32; 4])) -> Result<f32, CallbackFailure> {
    let old_bounds = drawable.bounds()?;
    drawable.set_bounds([0, 0, size, size])?;
    let path = drawable.adaptive_mask()?;
    let region = Region::new()?;
    let clip = Region::from_bounds([0, 0, size, size])?;
    region.set_path(Some(&path), Some(&clip))?;
    let hull_bounds = region.bounds()?;
    let iterator = RegionIterator::new(Some(&region))?;
    let mut area = 0i32;
    let mut rectangle = [0; 4];
    while iterator.next(&mut rectangle)? {
        area = area.wrapping_add(rectangle[2].wrapping_sub(rectangle[0])
            .wrapping_mul(rectangle[3].wrapping_sub(rectangle[1])));
    }
    let size_f = size as f32;
    set_bounds([hull_bounds[0] as f32 / size_f, hull_bounds[1] as f32 / size_f,
        1. - hull_bounds[2] as f32 / size_f, 1. - hull_bounds[3] as f32 / size_f]);
    drawable.set_bounds(old_bounds)?;
    Ok(area_scale(area as f32, area as f32, size.wrapping_mul(size) as f32))
}
fn area_scale(hull_area: f32, bounding_area: f32, full_area: f32) -> f32 {
    let hull_by_rect = hull_area / bounding_area;
    let required = if hull_by_rect < CIRCLE_AREA_BY_RECT { MAX_CIRCLE_AREA_FACTOR }
        else { MAX_SQUARE_AREA_FACTOR + LINEAR_SCALE_SLOPE * (1. - hull_by_rect) };
    let area_scale = hull_area / full_area;
    if area_scale > required { native_java_math_sdk::sqrt((required / area_scale) as f64) as f32 }
        else { 1. }
}
fn convert_to_convex_array(coordinates: &mut [f32], direction: i32, top: i32, bottom: i32) {
    let mut angles = vec![0.; coordinates.len() - 1];
    let first = top;
    let mut last = -1;
    let mut last_angle = f32::MAX;
    for i in top + 1..=bottom {
        if coordinates[i as usize] <= -1. { continue; }
        let mut start;
        if last_angle == f32::MAX { start = first; }
        else {
            let mut current = (coordinates[i as usize] - coordinates[last as usize])
                / (i - last) as f32;
            start = last;
            if (current - last_angle) * (direction as f32) < 0. {
                while start > first {
                    start -= 1;
                    current = (coordinates[i as usize] - coordinates[start as usize])
                        / (i - start) as f32;
                    if (current - angles[start as usize]) * (direction as f32) >= 0. { break; }
                }
            }
        }
        last_angle = (coordinates[i as usize] - coordinates[start as usize]) / (i - start) as f32;
        for j in start..i {
            angles[j as usize] = last_angle;
            coordinates[j as usize] = coordinates[start as usize] + last_angle * (j - start) as f32;
        }
        last = i;
    }
}
fn lock<T>(field: &Mutex<T>) -> MutexGuard<'_, T> {
    field.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
