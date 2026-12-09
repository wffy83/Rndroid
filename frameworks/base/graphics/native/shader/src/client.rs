// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Shader.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless Shader/LinearGradient SDK; no engine or lazy state is copied to APP.
#![deny(missing_docs)]
use native_application_abi::Reference;
use native_graphics_matrix_sdk::Matrix;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};

/// Same Framework-owned Shader allocation, independently retainable by Paint.
#[derive(Clone)]
pub struct Shader(native_application_abi::SharedReference);
/// Original Shader.TileMode closed API values.
#[derive(Clone,Copy)]
#[repr(i32)]
pub enum TileMode {
    /// Clamp to the gradient's end colors.
    Clamp=0,
    /// Repeat the gradient.
    Repeat=1,
    /// Alternate repeated directions.
    Mirror=2,
    /// Transparent outside the gradient interval.
    Decal=3,
}
impl Shader {
    /// Adopts a Shader result returned by the original Framework issuer.
    /// # Safety
    /// The reference is an owned Shader result from the allocating Framework.
    pub unsafe fn from_reference(reference: Reference) -> Self {
        Self(unsafe { native_application_abi::SharedReference::from_owned(reference) })
    }

    /// Original Shader.setLocalMatrix with the same nullable Matrix.
    pub fn set_local_matrix(&self, matrix: Option<&Matrix>) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_shader_sdk_set_local_matrix(shader: *const Reference,
                matrix: *const Reference) -> *mut c_void;
        }
        let failure = unsafe { native_shader_sdk_set_local_matrix(self.0.as_reference(),
            matrix.map_or(std::ptr::null(), |value| value.as_reference())) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original LinearGradient(float,float,float,float,int[],float[],TileMode).
    pub fn linear_colors(bounds:[f32;4],colors:Option<&[u32]>,positions:Option<&[f32]>,
        tile:Option<TileMode>)->Result<Self,CallbackFailure> {
        extern "C" { fn native_linear_gradient_sdk_new(x0:f32,y0:f32,x1:f32,y1:f32,
            colors:*const u32,color_count:usize,colors_present:bool,positions:*const f32,
            position_count:usize,positions_present:bool,tile:i32,tile_present:bool,
            output:*mut Reference)->*mut c_void; }
        let mut output=MaybeUninit::uninit();
        let failure=unsafe { native_linear_gradient_sdk_new(bounds[0],bounds[1],bounds[2],bounds[3],
            colors.map_or(std::ptr::null(),|a|a.as_ptr()),colors.map_or(0,|a|a.len()),colors.is_some(),
            positions.map_or(std::ptr::null(),|a|a.as_ptr()),positions.map_or(0,|a|a.len()),positions.is_some(),
            tile.map_or(0,|tile|tile as i32),tile.is_some(),output.as_mut_ptr()) };
        if failure.is_null(){Ok(Self(unsafe {native_application_abi::SharedReference::from_owned(output.assume_init())}))}
        else {Err(unsafe {CallbackFailure::from_owned_handle(failure)})}
    }
    /// Original RadialGradient(float,float,float,int[],float[],TileMode).
    pub fn radial_colors(center: [f32; 2], radius: f32, colors: &[u32],
        positions: Option<&[f32]>, tile: TileMode) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_radial_gradient_sdk_new(x: f32, y: f32, radius: f32,
                colors: *const u32, color_count: usize, positions: *const f32, position_count: usize,
                tile: i32, output: *mut Reference) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        unsafe {
            let failure = native_radial_gradient_sdk_new(center[0], center[1], radius, colors.as_ptr(),
                colors.len(), positions.map_or(std::ptr::null(), <[f32]>::as_ptr),
                positions.map_or(0, <[f32]>::len), tile as i32, output.as_mut_ptr());
            if failure.is_null() { Ok(Self(native_application_abi::SharedReference::from_owned(output.assume_init()))) }
            else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }

    /// Same original object borrowed synchronously by Paint.setShader.
    pub fn as_reference(&self)->&Reference { self.0.as_reference() }
}
