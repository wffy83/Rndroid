// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.graphics.Matrix's selected constructor and window-position operations.
//! SkMatrix allocation, algorithms and release remain in the same shared HWUI owner.

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_matrix_client;

/// Original Matrix API issuance; APPs retain the object, never its Rust layout.
pub mod sdk;

extern "C" {
    // API: M:android.graphics.Matrix#reset()
    fn native_graphics_matrix_reset(value: usize);
    // ABI-INTEROP: SkMatrixGlue::set
    fn native_graphics_matrix_set(value: usize, source: usize);
    // ABI-INTEROP: SkMatrixGlue::preConcat
    fn native_graphics_matrix_pre_concat(value: usize, source: usize);
    // ABI-INTEROP: SkMatrixGlue::equals
    fn native_graphics_matrix_equals(value: usize, other: usize) -> bool;
    fn native_graphics_matrix_create_identity() -> usize;
    fn native_graphics_matrix_destroy(handle: usize);
    // ABI-INTEROP: SkMatrixGlue::setRectToRect
    fn native_graphics_matrix_set_rect_to_rect(handle: usize, src: *const f32,
        dst: *const f32, scale_to_fit: i32) -> bool;
    // ABI-INTEROP: SkMatrixGlue::isIdentity
    fn native_graphics_matrix_is_identity(handle: usize) -> bool;
    // API: C:android.graphics.Matrix#Matrix(android.graphics.Matrix)
    fn native_graphics_matrix_create_copy(source: usize) -> usize;
    // API: M:android.graphics.Matrix#setTranslate(float,float)
    fn native_graphics_matrix_set_translate(handle: usize, dx: f32, dy: f32);
    // API: M:android.graphics.Matrix#setScale(float,float)
    fn native_graphics_matrix_set_scale(handle: usize, sx: f32, sy: f32);
    // API: M:android.graphics.Matrix#setScale(float,float,float,float)
    fn native_graphics_matrix_set_scale_pivot(handle: usize, sx: f32, sy: f32, px: f32, py: f32);
    // ABI-INTEROP: SkMatrixGlue::setRotate__FFF
    fn native_graphics_matrix_set_rotate_pivot(handle: usize, degrees: f32, px: f32, py: f32);
    // ABI-INTEROP: SkMatrixGlue::setRotate__F
    fn native_graphics_matrix_set_rotate(handle: usize, degrees: f32);
    // API: M:android.graphics.Matrix#postTranslate(float,float)
    fn native_graphics_matrix_post_translate(handle: usize, dx: f32, dy: f32);
    // API: M:android.graphics.Matrix#postScale(float,float,float,float)
    fn native_graphics_matrix_post_scale_pivot(handle: usize, sx: f32, sy: f32, px: f32, py: f32);
    // API: M:android.graphics.Matrix#getValues(float[])
    fn native_graphics_matrix_get_values(handle: usize, values: *mut f32);
    // API: M:android.graphics.Matrix#setValues(float[])
    fn native_graphics_matrix_set_values(handle: usize, values: *const f32);
    // API: M:android.graphics.Matrix#mapRect(android.graphics.RectF)
    fn native_graphics_matrix_map_rect(handle: usize, rectangle: *mut f32) -> bool;
    fn native_graphics_matrix_map_points(handle: usize, points: *mut f32, count: i32);
    // ABI-INTEROP: SkMatrixGlue::postConcat
    fn native_graphics_matrix_post_concat(handle: usize, other: usize);
    // ABI-INTEROP: SkMatrixGlue::invert
    fn native_graphics_matrix_invert(handle: usize, destination: usize) -> bool;
}

/// One Java Matrix object owning its distinct native SkMatrix. The private
/// handle is never copied; later mutable operations require exclusive access.
pub struct Matrix {
    native_handle: usize,
}

impl Matrix {
    /// Original postConcat; the same SkMatrix performs the multiplication.
    pub fn post_concat(&mut self, other: &Self) -> bool {
        unsafe { native_graphics_matrix_post_concat(self.native_handle, other.native_handle); }
        true
    }
    /// Original aliasing postConcat on the same native matrix.
    pub fn post_concat_self(&mut self) -> bool {
        unsafe { native_graphics_matrix_post_concat(self.native_handle, self.native_handle); }
        true
    }
    /// Original invert leaves the destination unchanged on singular input.
    pub fn invert(&self, destination: &mut Self) -> bool {
        unsafe { native_graphics_matrix_invert(self.native_handle, destination.native_handle) }
    }
    /// Original inverse may use this same matrix as its destination.
    pub fn invert_self(&mut self) -> bool {
        unsafe { native_graphics_matrix_invert(self.native_handle, self.native_handle) }
    }
    /// Original in-place point mapping by the same SkMatrix, including perspective.
    pub fn map_points(&self, points: &mut [[f32; 2]]) {
        let count = i32::try_from(points.len()).expect("Matrix points fit the original Java array");
        unsafe { native_graphics_matrix_map_points(self.native_handle, points.as_mut_ptr().cast(), count); }
    }

    /// Original reset of this same SkMatrix, without allocating a replacement.
    pub fn reset(&mut self) {
        unsafe { native_graphics_matrix_reset(self.native_handle); }
    }
    /// Original Matrix.set copies the same source SkMatrix into this object.
    pub fn set(&mut self, other: &Matrix) {
        unsafe { native_graphics_matrix_set(self.native_handle, other.native_handle); }
    }
    /// Original preConcat returns true after the mature SkMatrix mutation.
    pub fn pre_concat(&mut self, other: &Matrix) -> bool {
        unsafe { native_graphics_matrix_pre_concat(self.native_handle, other.native_handle); }
        true
    }
    /// Original same-object preConcat uses the same mature SkMatrix method;
    /// no scratch Matrix or caller-side multiplication is required.
    pub fn pre_concat_self(&mut self) -> bool {
        unsafe { native_graphics_matrix_pre_concat(self.native_handle, self.native_handle); }
        true
    }
    /// Original Matrix.equals uses the same SkMatrix operator==.
    pub fn equals(&self, other: &Matrix) -> bool {
        unsafe { native_graphics_matrix_equals(self.native_handle, other.native_handle) }
    }
    /// Borrow this same owned SkMatrix for the original RenderNode.getMatrix writer.
    /// The caller must not retain, destroy or replace the handle.
    pub fn native_handle_for_render_node(&mut self) -> usize { self.native_handle }
    /// Original SkMatrix identity query, including its cached type/NaN behavior.
    pub fn is_identity(&self) -> bool {
        unsafe { native_graphics_matrix_is_identity(self.native_handle) }
    }
    /// Corresponds to `new Matrix()` and `nCreate(0)`/`SkMatrix::reset()`.
    pub fn new() -> Self {
        let native_handle = unsafe { native_graphics_matrix_create_identity() };
        Self { native_handle }
    }
    /// Original copy constructor makes a distinct SkMatrix with the source's
    /// current values. A null source is the original identity constructor path.
    pub fn copy_of(source: Option<&Self>) -> Self {
        match source {
            Some(source) => Self { native_handle: unsafe {
                native_graphics_matrix_create_copy(source.native_handle)
            } },
            None => Self::new(),
        }
    }
    /// Original setTranslate on this same mutable Matrix allocation.
    pub fn set_translate(&mut self, dx: f32, dy: f32) {
        unsafe { native_graphics_matrix_set_translate(self.native_handle, dx, dy) };
    }
    /// Original setRectToRect with the two RectF values and ScaleToFit ordinal.
    /// The native SkMatrix owns the transform and its empty-rectangle behavior.
    pub fn set_rect_to_rect(&mut self, src: &RectF, dst: &RectF, scale_to_fit: i32) -> bool {
        debug_assert!((0..=3).contains(&scale_to_fit));
        let source = [src.left, src.top, src.right, src.bottom];
        let destination = [dst.left, dst.top, dst.right, dst.bottom];
        unsafe { native_graphics_matrix_set_rect_to_rect(self.native_handle,
            source.as_ptr(), destination.as_ptr(), scale_to_fit) }
    }
    /// Original non-pivot setScale resets this same SkMatrix to the two scales.
    /// No validation or preservation of the previous translation is added.
    pub fn set_scale(&mut self, sx: f32, sy: f32) {
        unsafe { native_graphics_matrix_set_scale(self.native_handle, sx, sy) };
    }
    /// Original four-coordinate setScale, delegated directly to mature SkMatrix.
    /// This resets the same matrix; it is not postScale or a caller-side formula.
    pub fn set_scale_pivot(&mut self, sx: f32, sy: f32, px: f32, py: f32) {
        unsafe { native_graphics_matrix_set_scale_pivot(self.native_handle, sx, sy, px, py); }
    }
    /// Original pivot setRotate, including native float and degree handling.
    pub fn set_rotate(&mut self, degrees: f32, px: f32, py: f32) {
        unsafe { native_graphics_matrix_set_rotate_pivot(self.native_handle, degrees, px, py) };
    }
    /// Original non-pivot setRotate, including SkMatrix's zero translation.
    pub fn set_rotate_origin(&mut self, degrees: f32) {
        unsafe { native_graphics_matrix_set_rotate(self.native_handle, degrees) };
    }
    /// Original postTranslate mutates the same SkMatrix and always returns true;
    /// it does not validate or clamp non-finite translations.
    pub fn post_translate(&mut self, dx: f32, dy: f32) -> bool {
        unsafe { native_graphics_matrix_post_translate(self.native_handle, dx, dy) };
        true
    }
    /// Original pivot postScale delegates to SkMatrix then returns true, including
    /// non-finite values. It does not adopt SkMatrix's internal return value.
    pub fn post_scale(&mut self, sx: f32, sy: f32, px: f32, py: f32) -> bool {
        unsafe { native_graphics_matrix_post_scale_pivot(self.native_handle, sx, sy, px, py) };
        true
    }
    /// Selected getValues writer into the actual WindowState float[9]. The Rust
    /// array type establishes this caller's original length check; nullable/short
    /// general SDK arrays are not covered by this exact-capacity entry.
    pub fn get_values(&self, values: &mut [f32; 9]) {
        unsafe { native_graphics_matrix_get_values(self.native_handle, values.as_mut_ptr()) };
    }
    /// Original setValues on this same native Matrix. This selected fixed-capacity
    /// window caller has already established the original array length contract.
    pub fn set_values(&mut self, values: &[f32; 9]) {
        unsafe { native_graphics_matrix_set_values(self.native_handle, values.as_ptr()) };
    }
    /// Original in-place mapRect; the shared SkMatrix maps all four corners and
    /// returns rectStaysRect independently of the written bounding rectangle.
    pub fn map_rect(&self, rectangle: &mut RectF) -> bool {
        let mut values = [rectangle.left, rectangle.top, rectangle.right, rectangle.bottom];
        let result = unsafe { native_graphics_matrix_map_rect(self.native_handle, values.as_mut_ptr()) };
        rectangle.left = values[0]; rectangle.top = values[1];
        rectangle.right = values[2]; rectangle.bottom = values[3];
        result
    }
}

impl Default for Matrix {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Matrix {
    fn drop(&mut self) {
        unsafe { native_graphics_matrix_destroy(self.native_handle) };
    }
}

/// `new RectF()`'s four zero-initialized public float fields.
#[derive(Debug, Default)]
pub struct RectF {
    /// Left coordinate.
    pub left: f32,
    /// Top coordinate.
    pub top: f32,
    /// Right coordinate.
    pub right: f32,
    /// Bottom coordinate.
    pub bottom: f32,
}
