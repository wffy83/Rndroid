// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use crate::native_graphics_matrix_client::Matrix;
use std::sync::Mutex;

struct Fields {
    matrix: Matrix,
    alpha: f32,
    _transformation_type: i32,
    clip: [i32; 4],
    has_clip: bool,
    insets: [i32; 4],
}

/// The same mutable Transformation held by ProgressBar or its Animation.
/// Matrix storage and release remain in mature HWUI, not a second engine.
pub struct Transformation(Mutex<Fields>);

impl Default for Transformation {
    fn default() -> Self { Self::new() }
}

impl Transformation {
    /// Original field initialization followed by clear/new Matrix.
    pub fn new() -> Self {
        Self(Mutex::new(Fields { matrix: Matrix::new(), alpha: 1.0,
            _transformation_type: 3, clip: [0; 4], has_clip: false, insets: [0; 4] }))
    }

    /// Original clear keeps the same Matrix and resets its mature native body.
    pub fn clear(&self) {
        let mut fields = self.0.lock().unwrap();
        fields.matrix.reset();
        fields.clip = [0; 4];
        fields.has_clip = false;
        fields.alpha = 1.0;
        fields._transformation_type = 3;
    }

    /// Original setAlpha does not clamp or validate non-finite input.
    pub fn set_alpha(&self, alpha: f32) { self.0.lock().unwrap().alpha = alpha; }

    /// The current alpha of this exact Transformation allocation.
    pub fn alpha(&self) -> f32 { self.0.lock().unwrap().alpha }

    /// Same mature SkMatrix setTranslate, not a caller-side matrix formula.
    pub fn set_translate(&self, dx: f32, dy: f32) { self.0.lock().unwrap().matrix.set_translate(dx, dy); }
    /// Original non-pivot Matrix.setScale on this exact Matrix allocation.
    pub fn set_scale(&self, sx: f32, sy: f32) { self.0.lock().unwrap().matrix.set_scale(sx, sy); }
    /// Original pivot Matrix.setScale, delegated directly to mature SkMatrix.
    pub fn set_scale_pivot(&self, sx: f32, sy: f32, px: f32, py: f32) {
        self.0.lock().unwrap().matrix.set_scale_pivot(sx, sy, px, py);
    }
    /// Original Matrix.setRotate for an origin pivot.
    pub fn set_rotate_origin(&self, degrees: f32) {
        self.0.lock().unwrap().matrix.set_rotate_origin(degrees);
    }
    /// Original Matrix.setRotate with a resolved nonzero pivot.
    pub fn set_rotate(&self, degrees: f32, px: f32, py: f32) {
        self.0.lock().unwrap().matrix.set_rotate(degrees, px, py);
    }
    /// Original Matrix.postTranslate after the Animation transformation.
    pub fn post_translate(&self, dx: f32, dy: f32) { self.0.lock().unwrap().matrix.post_translate(dx, dy); }
    /// Original fixed-size Matrix.getValues projection into the WM spec's array.
    pub fn matrix_values(&self) -> [f32; 9] {
        let mut output = [0.0; 9]; self.0.lock().unwrap().matrix.get_values(&mut output); output
    }
    /// Original nullable clip-state projection.
    pub fn clip_rect(&self) -> Option<[i32; 4]> {
        let f = self.0.lock().unwrap(); f.has_clip.then_some(f.clip)
    }
    /// Original Insets field, which clear/set intentionally do not reset.
    pub fn insets(&self) -> [i32; 4] { self.0.lock().unwrap().insets }
    /// Original setClipRect marks even an empty rectangle as present.
    pub fn set_clip_rect(&self, rectangle: [i32; 4]) {
        let mut f = self.0.lock().unwrap(); f.clip = rectangle; f.has_clip = true;
    }
    /// Original setInsets stores the four immutable scalar values.
    pub fn set_insets(&self, insets: [i32; 4]) { self.0.lock().unwrap().insets = insets; }
    /// Original compose uses the same mature preConcat and adds clip/insets in
    /// Java int space. Ordered short storage loans cannot deadlock each other;
    /// no interpolator/listener or final external release occurs within them.
    pub fn compose(&self, other: &Self) {
        if std::ptr::eq(self, other) {
            let mut f = self.0.lock().unwrap();
            let alpha = f.alpha;
            f.alpha *= alpha;
            f.matrix.pre_concat_self();
            if f.has_clip { for slot in &mut f.clip { *slot = slot.wrapping_add(*slot); } }
            for slot in &mut f.insets { *slot = slot.wrapping_add(*slot); }
        } else if (self as *const Self as usize) < (other as *const Self as usize) {
            let mut output = self.0.lock().unwrap();
            let input = other.0.lock().unwrap();
            compose_fields(&mut output, &input);
        } else {
            let input = other.0.lock().unwrap();
            let mut output = self.0.lock().unwrap();
            compose_fields(&mut output, &input);
        }
    }
}

fn compose_fields(output: &mut Fields, input: &Fields) {
    output.alpha *= input.alpha;
    output.matrix.pre_concat(&input.matrix);
    if input.has_clip {
        if output.has_clip {
            for (slot, value) in output.clip.iter_mut().zip(input.clip) { *slot = slot.wrapping_add(value); }
        } else { output.clip = input.clip; }
        output.has_clip = true;
    }
    for (slot, value) in output.insets.iter_mut().zip(input.insets) { *slot = slot.wrapping_add(value); }
}
