// Copyright (C) 2023 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Mesh CPU copy, mature validation/uniform builder and native finalizer.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod specification;
/// Original Mesh.TRIANGLES.
pub const TRIANGLES: i32 = 0;
/// Original Mesh.TRIANGLE_STRIP.
pub const TRIANGLE_STRIP: i32 = 1;
use native_core_oj::native_direct_buffer::geometry::{BufferError, GeometryBuffer};
use native_handler_runtime::CallbackFailure;
use specification::MeshSpecification;
use std::{ffi::c_void, ptr::NonNull};
type ErrorReceiver = unsafe extern "C" fn(*mut c_void, *const u8, usize);
#[repr(C)]
struct MeshInput {
    specification: *mut c_void,
    mode: i32,
    vertices: *const u8,
    vertices_length: usize,
    vertex_count: i32,
    vertex_offset: i32,
    indices: *const u8,
    indices_length: usize,
    index_count: i32,
    index_offset: i32,
    indexed: bool,
    bounds: [f32; 4],
}
extern "C" {
    // ABI-INTEROP: make, makeIndexed
    fn native_hwui_mesh_create(
        input: *const MeshInput,
        error: *mut c_void,
        receive: ErrorReceiver,
    ) -> *mut c_void;
    // ABI-INTEROP: MeshWrapper_destroy
    fn native_hwui_mesh_release(mesh: *mut c_void);
    // ABI-INTEROP: nativeUpdateFloatUniforms
    fn native_hwui_mesh_float_uniform(
        mesh: *mut c_void,
        name: *const u8,
        values: *const f32,
        count: usize,
        color: bool,
        error: *mut c_void,
        receive: ErrorReceiver,
    );
    // ABI-INTEROP: nativeUpdateIntUniforms
    fn native_hwui_mesh_int_uniform(
        mesh: *mut c_void,
        name: *const u8,
        values: *const i32,
        count: usize,
        error: *mut c_void,
        receive: ErrorReceiver,
    );
}
/// Same mature Mesh allocation, containing the original CPU vector and uniform builder.
pub struct Mesh(NonNull<c_void>);
unsafe impl Send for Mesh {}
impl Drop for Mesh {
    fn drop(&mut self) {
        unsafe {
            native_hwui_mesh_release(self.0.as_ptr());
        }
    }
}
impl crate::native_canvas::CanvasMesh for Mesh {
    unsafe fn native_mesh_wrapper(&self) -> *mut c_void {
        self.native_handle()
    }
}
impl Mesh {
    /// Original non-indexed constructor: mode first, then actual spec/buffer/bounds.
    pub fn new(
        specification: Option<&MeshSpecification>,
        mode: i32,
        vertices: Option<&GeometryBuffer<'_>>,
        vertex_count: i32,
        bounds: Option<[f32; 4]>,
    ) -> Result<Self, CallbackFailure> {
        Self::make(specification, mode, vertices, vertex_count, None, bounds)
    }
    /// Original indexed constructor: indexCount=capacity, offset=position, not remaining.
    /// # Safety
    /// indices is the actual ShortBuffer view (element_size_shift=1), not another
    /// primitive buffer reinterpreted as shorts; its original memory remains borrowed.
    pub unsafe fn indexed(
        specification: Option<&MeshSpecification>,
        mode: i32,
        vertices: Option<&GeometryBuffer<'_>>,
        vertex_count: i32,
        indices: Option<&GeometryBuffer<'_>>,
        bounds: Option<[f32; 4]>,
    ) -> Result<Self, CallbackFailure> {
        if mode != 0 && mode != 1 {
            return Err(argument("Invalid value passed in for mode parameter"));
        }
        let specification = specification.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let vertices = vertices.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let indices = indices.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bounds = bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Self::make(
            Some(specification),
            mode,
            Some(vertices),
            vertex_count,
            Some(indices),
            Some(bounds),
        )
    }
    fn make(
        specification: Option<&MeshSpecification>,
        mode: i32,
        vertices: Option<&GeometryBuffer<'_>>,
        vertex_count: i32,
        indices: Option<&GeometryBuffer<'_>>,
        bounds: Option<[f32; 4]>,
    ) -> Result<Self, CallbackFailure> {
        if mode != 0 && mode != 1 {
            return Err(argument("Invalid value passed in for mode parameter"));
        }
        let specification = specification.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let vertices = vertices.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bounds = bounds.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Native BufferUtils copies from the actual backing+position. The mature
        // Mesh still receives the original element offset; it is NOT reset to zero.
        let size = (vertex_count as usize).wrapping_mul(specification.stride());
        vertices
            .with_mesh_data(size, |vertices_data| {
                let mut input = MeshInput {
                    specification: unsafe { specification.native_handle() },
                    mode,
                    vertices: vertices_data.as_ptr(),
                    vertices_length: vertices_data.len(),
                    vertex_count,
                    vertex_offset: vertices.position(),
                    indices: std::ptr::null(),
                    indices_length: 0,
                    index_count: 0,
                    index_offset: 0,
                    indexed: indices.is_some(),
                    bounds,
                };
                if let Some(indices) = indices {
                    indices
                        .with_mesh_data((indices.capacity() as usize).wrapping_mul(2), |data| {
                            input.indices = data.as_ptr();
                            input.indices_length = data.len();
                            input.index_count = indices.capacity();
                            input.index_offset = indices.position();
                            unsafe { create(&input) }
                        })
                        .map_err(buffer_failure)?
                } else {
                    unsafe { create(&input) }
                }
            })
            .map_err(buffer_failure)?
    }
    /// Same actual Mesh borrowed by Canvas. Original caller serializes uniforms and drawing.
    /// # Safety
    /// This Mesh's native-finalizer lease remains live through the native draw call.
    pub unsafe fn native_handle(&self) -> *mut c_void {
        self.0.as_ptr()
    }
    /// Original float scalar/vecN family; N must be the selected overload's 1..4.
    pub fn set_float_uniform(
        &mut self,
        name: Option<&[u16]>,
        values: &[f32],
    ) -> Result<(), CallbackFailure> {
        self.set_float_values(name, Some(values), false)
    }
    /// Original float-array overload, including name-before-values null checks.
    pub fn set_float_array_uniform(
        &mut self,
        name: Option<&[u16]>,
        values: Option<&[f32]>,
    ) -> Result<(), CallbackFailure> {
        self.set_float_values(name, values, false)
    }
    fn set_float_values(
        &mut self,
        name: Option<&[u16]>,
        values: Option<&[f32]>,
        color: bool,
    ) -> Result<(), CallbackFailure> {
        let name = uniform_name(name)?;
        let values =
            values.ok_or_else(|| null_message("The uniform values parameter must not be null"))?;
        let mut error = None;
        unsafe {
            native_hwui_mesh_float_uniform(
                self.0.as_ptr(),
                name.as_ptr(),
                values.as_ptr(),
                values.len(),
                color,
                (&mut error as *mut Option<CallbackFailure>).cast(),
                receive_error,
            )
        };
        error.map_or(Ok(()), Err)
    }
    /// Original scalar/array int uniform methods share the mature uniform type/size checks.
    pub fn set_int_uniform(
        &mut self,
        name: Option<&[u16]>,
        values: Option<&[i32]>,
    ) -> Result<(), CallbackFailure> {
        let name = uniform_name(name)?;
        let values =
            values.ok_or_else(|| null_message("The uniform values parameter must not be null"))?;
        let mut error = None;
        unsafe {
            native_hwui_mesh_int_uniform(
                self.0.as_ptr(),
                name.as_ptr(),
                values.as_ptr(),
                values.len(),
                (&mut error as *mut Option<CallbackFailure>).cast(),
                receive_error,
            )
        };
        error.map_or(Ok(()), Err)
    }
    /// Original Color.valueOf(int).getComponents: sRGB components, not extended conversion.
    pub fn set_color_int_uniform(
        &mut self,
        name: Option<&[u16]>,
        color: u32,
    ) -> Result<(), CallbackFailure> {
        let components = crate::native_color_space::components_for_long((color as u64) << 32);
        self.set_float_values(name, Some(&components), true)
    }
    /// Original packed Color converts through the shared ColorSpace owner before name checks.
    pub fn set_color_long_uniform(
        &mut self,
        name: Option<&[u16]>,
        color: u64,
    ) -> Result<(), CallbackFailure> {
        let components = crate::native_color_space::packed_color_to_extended_srgb(color)?;
        self.set_float_values(name, Some(&components), true)
    }
    /// Original Color object fields (components/sameColorSpace), without a second converter.
    pub fn set_color_uniform(
        &mut self,
        name: Option<&[u16]>,
        color: Option<([f32; 4], &crate::native_color_space::HeaderColor)>,
    ) -> Result<(), CallbackFailure> {
        let (components, space) =
            color.ok_or_else(|| null_message("The color parameter must not be null"))?;
        let components = crate::native_color_space::components_to_extended_srgb(components, space)?;
        self.set_float_values(name, Some(&components), true)
    }
}
unsafe fn create(input: &MeshInput) -> Result<Mesh, CallbackFailure> {
    let mut error = None;
    let raw = native_hwui_mesh_create(
        input,
        (&mut error as *mut Option<CallbackFailure>).cast(),
        receive_error,
    );
    if let Some(error) = error {
        return Err(error);
    }
    NonNull::new(raw)
        .map(Mesh)
        .ok_or_else(|| argument("Mesh construction failed."))
}
fn buffer_failure(error: BufferError) -> CallbackFailure {
    argument(match error {
        BufferError::NativeOrder => "Must use a native order direct Buffer",
        BufferError::Remaining => "remaining() < size < needed",
        BufferError::State => "Invalid buffer position or limit",
        BufferError::Bounds => "Mesh data exceeds retained buffer allocation",
        BufferError::Capacity => "Invalid buffer capacity or element size",
    })
}
fn uniform_name(name: Option<&[u16]>) -> Result<Vec<u8>, CallbackFailure> {
    name.map(modified_utf8)
        .ok_or_else(|| null_message("The uniformName parameter must not be null"))
}
fn null_message(text: &str) -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(&text.to_utf16_vec()))
}
fn argument(text: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&text.to_utf16_vec()))
}
// Original ScopedUtfChars/GetStringUTFChars encoding. Embedded NUL and unpaired
// surrogate units are retained, not replaced through Rust String::from_utf16_lossy.
fn modified_utf8(text: &[u16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len() * 3 + 1);
    for &unit in text {
        if unit != 0 && unit < 0x80 {
            bytes.push(unit as u8);
        } else if unit < 0x800 {
            bytes.extend([0xc0 | (unit >> 6) as u8, 0x80 | (unit & 63) as u8]);
        } else {
            bytes.extend([
                0xe0 | (unit >> 12) as u8,
                0x80 | ((unit >> 6) & 63) as u8,
                0x80 | (unit & 63) as u8,
            ]);
        }
    }
    bytes.push(0);
    bytes
}
// ABI-INTEROP: jniThrowException
unsafe extern "C" fn receive_error(output: *mut c_void, bytes: *const u8, length: usize) {
    let bytes = std::slice::from_raw_parts(bytes, length);
    let mut text = Vec::with_capacity(length);
    let mut index = 0;
    while index < bytes.len() {
        let first = bytes[index];
        index += 1;
        if first < 0x80 {
            text.push(first as u16);
        } else if first & 0xe0 == 0xc0 && index < bytes.len() {
            text.push((((first & 31) as u16) << 6) | ((bytes[index] & 63) as u16));
            index += 1;
        } else if first & 0xf0 == 0xe0 && index + 1 < bytes.len() {
            text.push(
                (((first & 15) as u16) << 12)
                    | (((bytes[index] & 63) as u16) << 6)
                    | ((bytes[index + 1] & 63) as u16),
            );
            index += 2;
        } else if first & 0xf8 == 0xf0 && index + 2 < bytes.len() {
            let value = (((first & 7) as u32) << 18)
                | (((bytes[index] & 63) as u32) << 12)
                | (((bytes[index + 1] & 63) as u32) << 6)
                | ((bytes[index + 2] & 63) as u32);
            let value = value.wrapping_sub(0x10000);
            text.push((0xd800 + (value >> 10)) as u16);
            text.push((0xdc00 + (value & 1023)) as u16);
            index += 3;
        } else {
            text.push(0xfffd);
        }
    }
    *output.cast::<Option<CallbackFailure>>() =
        Some(native_throwable_sdk::illegal_argument_message(Some(&text)));
}
