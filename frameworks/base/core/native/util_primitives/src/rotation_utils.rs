// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/RotationUtils.java, all ten methods.
//! Stateless utility: no fields, retained references, locks, callbacks, threads,
//! GC dependencies or static initialization. The implicit empty constructor has
//! no Native object. Arguments are synchronous loans, ending at return; Insets
//! results retain the original immutable allocation or its existing factory's
//! allocation. Matrix and Transaction mutations stay in their original owners;
//! this utility neither applies/closes a transaction nor releases its surface.
use crate::native_geometry::PointF;
use crate::native_graphics_insets::Insets;
use crate::native_graphics_matrix_client::Matrix;
use crate::native_graphics_point_client::Point;
use native_handler_runtime::CallbackFailure;
use crate::native_rect::Rect;
use crate::native_surface::{ROTATION_0, ROTATION_180, ROTATION_270, ROTATION_90};
use crate::native_surface_control_client::{SurfaceControl, Transaction};
use std::sync::Arc;

/// Original nullable/identity-preserving Insets rotation. Null and the same
/// shared NONE return before rotation validation; zero rotation retains input.
pub fn rotate_insets(
    insets: Option<&Arc<Insets>>,
    rotation: i32,
) -> Result<Option<Arc<Insets>>, CallbackFailure> {
    let Some(insets) = insets else {
        return Ok(None);
    };
    if Arc::ptr_eq(insets, &Insets::none()) {
        return Ok(Some(insets.clone()));
    }
    let rotated = match rotation {
        ROTATION_0 => insets.clone(),
        ROTATION_90 => Insets::of(insets.top, insets.right, insets.bottom, insets.left),
        ROTATION_180 => Insets::of(insets.right, insets.bottom, insets.left, insets.top),
        ROTATION_270 => Insets::of(insets.bottom, insets.left, insets.top, insets.right),
        _ => return Err(unknown_rotation("unknown rotation: ", rotation)),
    };
    Ok(Some(rotated))
}

/// Original old/new-rotation overload. Parent is the current four-field loan,
/// copied before the mutation so the same Rect may legally be both arguments.
pub fn rotate_bounds_from_to(
    bounds: Option<&mut Rect>,
    parent: Option<Rect>,
    old_rotation: i32,
    new_rotation: i32,
) -> Result<(), CallbackFailure> {
    rotate_bounds_in_parent(bounds, parent, delta_rotation(old_rotation, new_rotation))
}

/// Original Rect-parent overload: read right/bottom (not width/height) before
/// dereferencing bounds. The parent is otherwise unchanged, including offsets.
pub fn rotate_bounds_in_parent(
    bounds: Option<&mut Rect>,
    parent: Option<Rect>,
    rotation: i32,
) -> Result<(), CallbackFailure> {
    let parent = parent.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    rotate_bounds(bounds, parent.right, parent.bottom, rotation)
}

/// Original integer-parent overload, mutating only bounds. Even zero/unknown
/// rotation first reads bounds; unknown rotation then leaves it unchanged.
pub fn rotate_bounds(
    bounds: Option<&mut Rect>,
    parent_width: i32,
    parent_height: i32,
    rotation: i32,
) -> Result<(), CallbackFailure> {
    let bounds = bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    bounds.rotate_within(parent_width, parent_height, rotation);
    Ok(())
}

/// Original single correction by four, not modular normalization. Arbitrary
/// signed inputs retain Java int overflow and may yield values outside 0..3.
pub fn delta_rotation(old_rotation: i32, new_rotation: i32) -> i32 {
    let delta = new_rotation.wrapping_sub(old_rotation);
    if delta < 0 {
        delta.wrapping_add(4)
    } else {
        delta
    }
}

/// Original column-major CCW mutation of the same SurfaceControl transaction.
/// Unknown rotations do nothing without touching nullable arguments. On a
/// recognized rotation, transaction null precedes surface null/released errors.
pub fn rotate_surface(
    transaction: Option<&mut Transaction>,
    surface: Option<&SurfaceControl>,
    rotation: i32,
) -> Result<(), CallbackFailure> {
    let matrix = match rotation {
        ROTATION_0 => [1.0, 0.0, 0.0, 1.0],
        ROTATION_90 => [0.0, -1.0, 1.0, 0.0],
        ROTATION_180 => [-1.0, 0.0, 0.0, -1.0],
        ROTATION_270 => [0.0, 1.0, -1.0, 0.0],
        _ => return Ok(()),
    };
    let transaction = transaction.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let surface = surface.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    transaction.set_matrix(surface, matrix[0], matrix[1], matrix[2], matrix[3])?;
    Ok(())
}

/// Original in-place Point mutation with signed Java int subtraction. Null is
/// read even for zero/unknown rotation; dimensions are neither checked nor clamped.
pub fn rotate_point(
    point: Option<&mut Point>,
    rotation: i32,
    parent_width: i32,
    parent_height: i32,
) -> Result<(), CallbackFailure> {
    let point = point.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let x = point.x;
    match rotation {
        ROTATION_90 => {
            point.x = point.y;
            point.y = parent_width.wrapping_sub(x);
        }
        ROTATION_180 => {
            point.x = parent_width.wrapping_sub(point.x);
            point.y = parent_height.wrapping_sub(point.y);
        }
        ROTATION_270 => {
            point.x = parent_height.wrapping_sub(point.y);
            point.y = x;
        }
        _ => {}
    }
    Ok(())
}

/// Original float PointF overload, operating on its same two fields. No
/// integer conversion, finite check, fused operation or zero normalization.
pub fn rotate_point_f(
    point: Option<&mut PointF>,
    rotation: i32,
    parent_width: f32,
    parent_height: f32,
) -> Result<(), CallbackFailure> {
    let point = point.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let x = point.x;
    match rotation {
        ROTATION_90 => {
            point.x = point.y;
            point.y = parent_width - x;
        }
        ROTATION_180 => {
            point.x = parent_width - point.x;
            point.y = parent_height - point.y;
        }
        ROTATION_270 => {
            point.x = parent_height - point.y;
            point.y = x;
        }
        _ => {}
    }
    Ok(())
}

/// Original Matrix reset/setRotate/postTranslate sequence. Unknown rotation
/// throws before reading out; a valid rotation with null out throws NPE.
pub fn transform_physical_to_logical_coordinates(
    rotation: i32,
    physical_width: i32,
    physical_height: i32,
    out: Option<&mut Matrix>,
) -> Result<(), CallbackFailure> {
    let (degrees, dx, dy) = match rotation {
        ROTATION_0 => {
            out.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .reset();
            return Ok(());
        }
        ROTATION_90 => (270.0, 0.0, physical_width as f32),
        ROTATION_180 => (180.0, physical_width as f32, physical_height as f32),
        ROTATION_270 => (90.0, physical_height as f32, 0.0),
        _ => return Err(unknown_rotation("Unknown rotation: ", rotation)),
    };
    let out = out.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    out.set_rotate_origin(degrees);
    out.post_translate(dx, dy);
    Ok(())
}

/// Original reversal: only 90 and 270 exchange, including unchanged invalid input.
pub fn reverse_rotation_direction_around_z_axis(rotation: i32) -> i32 {
    match rotation {
        ROTATION_90 => ROTATION_270,
        ROTATION_270 => ROTATION_90,
        other => other,
    }
}

fn unknown_rotation(prefix: &str, rotation: i32) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(
        &format!("{prefix}{rotation}")
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}

/// Rotates an Insets.of value and reads the result synchronously.
/// # Safety
/// The input and output each address four live coordinates.
// API: M:android.util.RotationUtils#rotateInsets(android.graphics.Insets,int)
#[no_mangle]
pub unsafe extern "C" fn native_rotation_utils_sdk_rotate_insets(
    insets: *const i32, rotation: i32, rotated: *mut i32,
) -> *mut std::ffi::c_void {
    let [left, top, right, bottom] = insets.cast::<[i32; 4]>().read();
    let original = Insets::of(left, top, right, bottom);
    match rotate_insets(Some(&original), rotation) {
        Ok(Some(result)) => {
            rotated.cast::<[i32; 4]>().write([result.left, result.top, result.right, result.bottom]);
            std::ptr::null_mut()
        }
        Ok(None) => native_throwable_sdk::null_pointer_failure().into_owned_handle(),
        Err(failure) => failure.into_owned_handle(),
    }
}
