// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LayerDrawable constructor SDK; keeps the array's real nullable child identities.
use super::*;

pub(super) type Constructor = unsafe extern "C" fn(
    *const *const Reference, usize, bool, *mut class_abi::DrawableValue,
) -> *mut c_void;

pub(super) fn new_drawable_with_layers(
    layers: Option<&[Option<&Drawable>]>, constructor: Constructor,
) -> Result<Drawable, CallbackFailure> {
    let mut input = Vec::new();
    if let Some(layers) = layers {
        input.try_reserve_exact(layers.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        input.extend(layers.iter().map(|layer| layer.map_or(std::ptr::null(), |layer| layer.as_reference())));
    }
    let mut output = MaybeUninit::uninit();
    unsafe {
        check(constructor(input.as_ptr(), input.len(), layers.is_some(), output.as_mut_ptr()))?;
        Ok(Drawable::from_value(output.assume_init()))
    }
}

impl Drawable {
    /// Original nullable-array LayerDrawable constructor over the same children.
    /// # Safety
    /// Every nonnull child is its live canonical Drawable; original graphics
    /// serialization and source guards cover construction and release RETURN.
    pub unsafe fn new_layer(layers: Option<&[Option<&Drawable>]>) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_layer_drawable_sdk_new(
                layers: *const *const Reference,
                length: usize,
                present: bool,
                output: *mut super::class_abi::DrawableValue,
            ) -> *mut c_void;
        }
        new_drawable_with_layers(layers, native_layer_drawable_sdk_new)
    }
}
