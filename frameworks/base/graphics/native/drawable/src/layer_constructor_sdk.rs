// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! Original LayerDrawable public constructor over original owner allocations.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
/// Original constructor allocation, child assignment and padding sequence.
/// # Safety
/// Same canonical nullable children, synchronous array and writable output;
/// original graphics serialization and all argument leases last through RETURN.
// API: C:android.graphics.drawable.LayerDrawable#<init>(android.graphics.drawable.Drawable[])
#[no_mangle]
pub unsafe extern "C" fn native_layer_drawable_sdk_new(
    layers: *const *const Reference,
    length: usize,
    present: bool,
    output: *mut crate::native_graphics_drawable::class_abi::DrawableValue,
) -> *mut c_void {
    new_layers(layers, length, present, output, false)
}

/// # Safety
/// Same canonical nullable children, original graphics owner and writable output.
// API: C:android.graphics.drawable.TransitionDrawable#<init>(android.graphics.drawable.Drawable[])
#[no_mangle]
pub unsafe extern "C" fn native_transition_drawable_sdk_new(
    layers: *const *const Reference,
    length: usize,
    present: bool,
    output: *mut crate::native_graphics_drawable::class_abi::DrawableValue,
) -> *mut c_void {
    new_layers(layers, length, present, output, true)
}

unsafe fn new_layers(
    layers: *const *const Reference,
    length: usize,
    present: bool,
    output: *mut crate::native_graphics_drawable::class_abi::DrawableValue,
    transition: bool,
) -> *mut c_void {
    let result = (|| {
        let instance = super::super::DrawableInstance::new_layer_without_resources(transition)
            .map_err(super::super::owner_abi::property_failure)?;
        let handle = super::super::owner_abi::own_instance(instance);
        let raw = handle.as_native_handle();
        let object = Arc::new(Mutex::new(handle));
        if !present {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"layers must be non-null".to_utf16_vec(),
            )));
        }
        let input = if length == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(layers, length)
        };
        let mut children = Vec::new();
        children
            .try_reserve_exact(length)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for pointer in input {
            children.push(
                pointer
                    .as_ref()
                    .map(|value| original_instance(value))
                    .transpose()?,
            );
        }
        super::super::borrow_instance(raw).construct_layers(children)?;
        output.write(crate::native_graphics_drawable::class_abi::DrawableValue::from_owner(reference(&object)));
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
