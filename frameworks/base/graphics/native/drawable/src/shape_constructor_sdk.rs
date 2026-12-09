// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! Public Shape/ShapeDrawable constructors, folded into original Frame Drawable owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use super::super::model::shape_drawable::RoundRectShape;
// API: C:android.graphics.drawable.shapes.RoundRectShape#<init>(float[],android.graphics.RectF,float[])
unsafe extern "C" fn retain_shape(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Mutex<RoundRectShape>>());
}
// API: C:android.graphics.drawable.shapes.RoundRectShape#<init>(float[],android.graphics.RectF,float[])
unsafe extern "C" fn release_shape(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Mutex<RoundRectShape>>()));
}
unsafe fn copy_array(
    input: *const f32,
    length: usize,
    present: bool,
) -> Result<Option<Vec<f32>>, CallbackFailure> {
    if !present {
        return Ok(None);
    }
    let mut output = Vec::new();
    output
        .try_reserve_exact(length)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    if length != 0 {
        output.extend_from_slice(std::slice::from_raw_parts(input, length));
    }
    Ok(Some(output))
}
/// Constructs the original RoundRectShape in the shared Drawable owner.
/// # Safety
/// Present arrays and inset are readable for this synchronous constructor;
/// output is writable and becomes owned only on success.
// API: C:android.graphics.drawable.shapes.RoundRectShape#<init>(float[],android.graphics.RectF,float[])
#[no_mangle]
pub unsafe extern "C" fn native_round_rect_shape_sdk_new(
    outer: *const f32,
    outer_length: usize,
    outer_present: bool,
    inset: *const [f32; 4],
    inner: *const f32,
    inner_length: usize,
    inner_present: bool,
    output: *mut Reference,
) -> *mut c_void {
    let result = (|| {
        if outer_present && outer_length < 8 {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(
                Some(
                    &"outer radii must have >= 8 values"
                        .to_utf16_vec(),
                ),
            ));
        }
        if inner_present && inner_length < 8 {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(
                Some(
                    &"inner radii must have >= 8 values"
                        .to_utf16_vec(),
                ),
            ));
        }
        let outer = copy_array(outer, outer_length, outer_present)?;
        let inner = copy_array(inner, inner_length, inner_present)?;
        let shape = RoundRectShape::new(outer, inset.as_ref().copied(), inner)?;
        output.write(unsafe { Reference::from_class_parts(
            Arc::into_raw(Arc::new(Mutex::new(shape))).cast(),
            retain_shape,
            release_shape, SHAPE_REFERENCE_CLASS.identity()) });
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Constructs ShapeDrawable retaining the same optional original Shape.
/// # Safety
/// A nonnull Shape is this owner's canonical reference; output is writable
/// and becomes owned only on success, on the original serialized graphics owner.
// API: C:android.graphics.drawable.ShapeDrawable#<init>(android.graphics.drawable.shapes.Shape)
#[no_mangle]
pub unsafe extern "C" fn native_shape_drawable_sdk_new(
    shape: *const Reference,
    output: *mut crate::native_graphics_drawable::class_abi::DrawableValue,
) -> *mut c_void {
    let result = (|| {
        let shape = shape
            .as_ref()
            .map(|shape| {
                if !shape.has_class(SHAPE_REFERENCE_CLASS.identity())
                {
                    return Err(CallbackFailure::new(InvalidDrawableReceiver));
                }
                Arc::increment_strong_count(shape.as_ptr().cast::<Mutex<RoundRectShape>>());
                Ok(Arc::from_raw(shape.as_ptr().cast::<Mutex<RoundRectShape>>()))
            })
            .transpose()?;
        let instance = super::super::DrawableInstance::new_shape_without_resources(shape)
            .map_err(super::super::owner_abi::property_failure)?;
        let handle = super::super::owner_abi::own_instance(instance);
        output.write(crate::native_graphics_drawable::class_abi::DrawableValue::from_owner(reference(&Arc::new(Mutex::new(handle)))));
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static SHAPE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
