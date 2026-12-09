// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected ShapeDrawable/RoundRectShape constructor API, owned solely by Frame.
use super::*;
/// Original RoundRectShape retained in the shared Framework owner.
pub struct RoundRectShape(Reference);
impl RoundRectShape {
    /// The cold Desktop consumer transfers its unique, no-longer-mutated
    /// radius array contents to this original Shape; no aliased array is read
    /// through this selected constructor transport.
    /// # Safety
    /// Selected arrays are not read or mutated through another alias after this
    /// synchronous constructor; use remains on the original graphics owner.
    pub unsafe fn new(
        outer: Option<&[f32]>,
        inset: Option<[f32; 4]>,
        inner: Option<&[f32]>,
    ) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_round_rect_shape_sdk_new(
                outer: *const f32,
                outer_length: usize,
                outer_present: bool,
                inset: *const [f32; 4],
                inner: *const f32,
                inner_length: usize,
                inner_present: bool,
                output: *mut Reference,
            ) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        check(native_round_rect_shape_sdk_new(
            outer.map_or(std::ptr::null(), |value| value.as_ptr()),
            outer.map_or(0, |value| value.len()),
            outer.is_some(),
            inset.as_ref().map_or(std::ptr::null(), |value| value),
            inner.map_or(std::ptr::null(), |value| value.as_ptr()),
            inner.map_or(0, |value| value.len()),
            inner.is_some(),
            output.as_mut_ptr(),
        ))?;
        Ok(Self(output.assume_init()))
    }
}
impl Drawable {
    /// Constructs the original ShapeDrawable retaining the same optional Shape.
    /// # Safety
    /// Original serialized graphics owner and canonical Shape; its retained
    /// reference and any failure stay valid through the API return.
    pub unsafe fn new_shape(shape: Option<&RoundRectShape>) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_shape_drawable_sdk_new(
                shape: *const Reference,
                output: *mut super::class_abi::DrawableValue,
            ) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        check(native_shape_drawable_sdk_new(
            shape.map_or(std::ptr::null(), |shape| &shape.0),
            output.as_mut_ptr(),
        ))?;
        Ok(Self::from_value(output.assume_init()))
    }
}
