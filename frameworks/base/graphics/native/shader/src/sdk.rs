// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Shader.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Shader API references, issued only by this shared Framework owner.
use crate::native_graphics_shader::Shader;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};

// API: C:android.graphics.LinearGradient#<init>(float,float,float,float,int[],float[],android.graphics.Shader.TileMode)
unsafe extern "C" fn retain(data:*const c_void) { Arc::increment_strong_count(data.cast::<Shader>()); }
// API: C:android.graphics.LinearGradient#<init>(float,float,float,float,int[],float[],android.graphics.Shader.TileMode)
unsafe extern "C" fn release(data:*const c_void) { drop(Arc::from_raw(data.cast::<Shader>())); }

/// Borrows exactly the original Shader allocation supplied to an Android API.
/// # Safety
/// The resident reference remains live and is issued by this same Shader owner.
pub unsafe fn from_reference(reference:&Reference)->Result<Arc<Shader>,CallbackFailure> {
    if !reference.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Shader argument is not its original Framework allocation")));
    }
    Arc::increment_strong_count(reference.as_ptr().cast::<Shader>());
    Ok(Arc::from_raw(reference.as_ptr().cast::<Shader>()))
}

/// Publishes the same original Shader allocation from its subclass constructor.
pub fn reference(shader: Arc<Shader>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(shader).cast(), retain, release, REFERENCE_CLASS.identity()) }
}

/// # Safety
/// Shader and nullable Matrix are the original issuer references for this synchronous call.
// API: M:android.graphics.Shader#setLocalMatrix(android.graphics.Matrix)
#[no_mangle]
pub unsafe extern "C" fn native_shader_sdk_set_local_matrix(shader: *const Reference,
    matrix: *const Reference) -> *mut c_void {
    let result = (|| {
        let shader = from_reference(shader.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let matrix = matrix.as_ref().map(|value| crate::native_graphics_matrix_client::sdk::acquire(value)).transpose()?;
        let guard = matrix.as_ref().map(|matrix|
            matrix.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        shader.set_local_matrix(guard.as_deref());
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original int-array constructor, including nullable array/tile distinctions.
/// # Safety
/// Arrays borrow their original initialized elements; output is an uninitialized
/// owned-out slot, written only after successful original construction.
// API: C:android.graphics.LinearGradient#<init>(float,float,float,float,int[],float[],android.graphics.Shader.TileMode)
#[no_mangle]
pub unsafe extern "C" fn native_linear_gradient_sdk_new(x0:f32,y0:f32,x1:f32,y1:f32,
    colors:*const u32,color_count:usize,colors_present:bool,positions:*const f32,
    position_count:usize,positions_present:bool,tile:i32,tile_present:bool,
    output:*mut Reference)->*mut c_void {
    let result=(|| {
        let colors=colors_present.then(||if color_count==0 { &[][..] }
            else { std::slice::from_raw_parts(colors,color_count) });
        let positions=positions_present.then(||if position_count==0 { &[][..] }
            else { std::slice::from_raw_parts(positions,position_count) });
        let shader=Shader::linear_colors([x0,y0,x1,y1],colors,positions,tile_present.then_some(tile))?;
        output.write(reference(shader));
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}


/// # Safety
/// Nonempty arrays borrow initialized elements for this synchronous constructor.
/// On success the output receives one original Shader reference.
// API: C:android.graphics.RadialGradient#<init>(float,float,float,int[],float[],android.graphics.Shader.TileMode)
#[no_mangle]
pub unsafe extern "C" fn native_radial_gradient_sdk_new(x: f32, y: f32, radius: f32,
    colors: *const u32, color_count: usize, positions: *const f32, position_count: usize,
    tile: i32, output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let colors = if colors.is_null() {
            None
        } else {
            Some(std::slice::from_raw_parts(colors, color_count))
        };
        let positions = if positions.is_null() {
            None
        } else {
            Some(std::slice::from_raw_parts(positions, position_count))
        };
        let shader = Shader::radial_colors([x, y], radius, colors, positions, Some(tile))?;
        output.write(reference(shader));
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
