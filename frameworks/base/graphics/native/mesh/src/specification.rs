// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original MeshSpecification immutable attributes, varyings and mature SkMeshSpecification.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_color_space::HeaderColor;
/// Original alpha-type unknown.
pub const ALPHA_TYPE_UNKNOWN: i32 = 0;
/// Original alpha-type opaque.
pub const ALPHA_TYPE_OPAQUE: i32 = 1;
/// Original alpha-type premultiplied.
pub const ALPHA_TYPE_PREMULTIPLIED: i32 = 2;
/// Original alpha-type unpremultiplied.
pub const ALPHA_TYPE_UNPREMULTIPLIED: i32 = 3;
/// Original scalar float attribute/varying type.
pub const TYPE_FLOAT: i32 = 0;
/// Original float2 type.
pub const TYPE_FLOAT2: i32 = 1;
/// Original float3 type.
pub const TYPE_FLOAT3: i32 = 2;
/// Original float4 type.
pub const TYPE_FLOAT4: i32 = 3;
/// Original ubyte4 attribute type.
pub const TYPE_UBYTE4: i32 = 4;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr::NonNull, sync::Arc};
#[repr(C)]
pub(super) struct AttributeInput {
    kind: i32,
    offset: i32,
    name: *const u8,
    length: usize,
}
#[repr(C)]
pub(super) struct VaryingInput {
    kind: i32,
    name: *const u8,
    length: usize,
}
extern "C" {
    // ABI-INTEROP: SkMeshSpecification::Make
    fn native_hwui_mesh_spec_create(
        attributes: *const AttributeInput,
        attributes_length: usize,
        stride: i32,
        varyings: *const VaryingInput,
        varyings_length: usize,
        vertex: *const u8,
        vertex_length: usize,
        fragment: *const u8,
        fragment_length: usize,
        color_space: *mut c_void,
        color_present: bool,
        alpha: i32,
        alpha_present: bool,
        error: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    ) -> *mut c_void;
    // ABI-INTEROP: MeshSpecification_safeUnref
    fn native_hwui_mesh_spec_release(specification: *mut c_void);
    // ABI-INTEROP: SkMeshSpecification
    fn native_hwui_mesh_spec_stride(specification: *const c_void) -> usize;
}
/// Original Attribute fields, with no added constructor validation or name repair.
pub struct Attribute {
    kind: i32,
    offset: i32,
    name: Option<Arc<[u16]>>,
}
impl Attribute {
    /// Original constructor, including nullable mName.
    pub fn new(kind: i32, offset: i32, name: Option<Arc<[u16]>>) -> Self {
        Self { kind, offset, name }
    }
    /// Original getType.
    pub fn kind(&self) -> i32 {
        self.kind
    }
    /// Original getOffset.
    pub fn offset(&self) -> i32 {
        self.offset
    }
    /// Original nullable getName, even though annotated NonNull.
    pub fn name(&self) -> Option<Arc<[u16]>> {
        self.name.clone()
    }
    /// Original class-specific toString, preserving unpaired UTF-16 units.
    pub fn to_string_utf16(&self) -> Vec<u16> {
        let mut text = format!(
            "Attribute{{mType={}, mOffset={}, mName='",
            self.kind, self.offset
        )
        .to_utf16_vec();
        text.extend(self.name.as_deref().unwrap_or(&[110, 117, 108, 108]));
        text.extend("'}".encode_utf16());
        text
    }
}
/// Original Varying fields; type/name validation remains the mature specification.
pub struct Varying {
    kind: i32,
    name: Option<Arc<[u16]>>,
}
impl Varying {
    /// Original constructor, no shader-name validation.
    pub fn new(kind: i32, name: Option<Arc<[u16]>>) -> Self {
        Self { kind, name }
    }
    /// Original getType.
    pub fn kind(&self) -> i32 {
        self.kind
    }
    /// Original nullable getName.
    pub fn name(&self) -> Option<Arc<[u16]>> {
        self.name.clone()
    }
    /// Original string form, without lossy UTF-16 conversion.
    pub fn to_string_utf16(&self) -> Vec<u16> {
        let mut text = format!("Varying{{mType={}, mName='", self.kind)
            .to_utf16_vec();
        text.extend(self.name.as_deref().unwrap_or(&[110, 117, 108, 108]));
        text.extend("'}".encode_utf16());
        text
    }
}
/// Same retained mature SkMeshSpecification, immutable and shared with actual Mesh.
pub struct MeshSpecification(NonNull<c_void>);
unsafe impl Send for MeshSpecification {}
unsafe impl Sync for MeshSpecification {}
impl Drop for MeshSpecification {
    fn drop(&mut self) {
        unsafe {
            native_hwui_mesh_spec_release(self.0.as_ptr());
        }
    }
}
impl MeshSpecification {
    /// Original default Make uses Skia's original default ColorSpace/alpha.
    pub fn make(
        attributes: Option<&[Option<Attribute>]>,
        stride: i32,
        varyings: Option<&[Option<Varying>]>,
        vertex: Option<&[u16]>,
        fragment: Option<&[u16]>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        Self::make_impl(attributes, stride, varyings, vertex, fragment, None, None)
    }
    /// Original explicit ColorSpace is evaluated before entering native extraction.
    pub fn make_in_color_space(
        attributes: Option<&[Option<Attribute>]>,
        stride: i32,
        varyings: Option<&[Option<Varying>]>,
        vertex: Option<&[u16]>,
        fragment: Option<&[u16]>,
        color: Option<&HeaderColor>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let color = color
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .native_instance()?;
        Self::make_impl(
            attributes,
            stride,
            varyings,
            vertex,
            fragment,
            Some(color),
            None,
        )
    }
    /// Original explicit alpha is passed unchanged to the mature Make validation.
    pub fn make_with_alpha(
        attributes: Option<&[Option<Attribute>]>,
        stride: i32,
        varyings: Option<&[Option<Varying>]>,
        vertex: Option<&[u16]>,
        fragment: Option<&[u16]>,
        color: Option<&HeaderColor>,
        alpha: i32,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let color = color
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .native_instance()?;
        Self::make_impl(
            attributes,
            stride,
            varyings,
            vertex,
            fragment,
            Some(color),
            Some(alpha),
        )
    }
    fn make_impl(
        attributes: Option<&[Option<Attribute>]>,
        stride: i32,
        varyings: Option<&[Option<Varying>]>,
        vertex: Option<&[u16]>,
        fragment: Option<&[u16]>,
        color: Option<*mut c_void>,
        alpha: Option<i32>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let attributes = attributes.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut names = Vec::with_capacity(attributes.len());
        for attribute in attributes {
            let attribute = attribute
                .as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            names.push(super::modified_utf8(
                attribute
                    .name
                    .as_deref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            ));
        }
        let attributes = attributes
            .iter()
            .zip(&names)
            .map(|(value, name)| {
                let value = value.as_ref().expect("original extraction above");
                AttributeInput {
                    kind: value.kind,
                    offset: value.offset,
                    name: name.as_ptr(),
                    length: name.len() - 1,
                }
            })
            .collect::<Vec<_>>();
        let varyings = varyings.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut varying_names = Vec::with_capacity(varyings.len());
        for varying in varyings {
            let varying = varying
                .as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            varying_names.push(super::modified_utf8(
                varying
                    .name
                    .as_deref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            ));
        }
        let varyings = varyings
            .iter()
            .zip(&varying_names)
            .map(|(value, name)| {
                let value = value.as_ref().expect("original extraction above");
                VaryingInput {
                    kind: value.kind,
                    name: name.as_ptr(),
                    length: name.len() - 1,
                }
            })
            .collect::<Vec<_>>();
        let vertex =
            super::modified_utf8(vertex.ok_or_else(native_throwable_sdk::null_pointer_failure)?);
        let fragment =
            super::modified_utf8(fragment.ok_or_else(native_throwable_sdk::null_pointer_failure)?);
        let mut error = None;
        let raw = unsafe {
            native_hwui_mesh_spec_create(
                attributes.as_ptr(),
                attributes.len(),
                stride,
                varyings.as_ptr(),
                varyings.len(),
                vertex.as_ptr(),
                vertex.len() - 1,
                fragment.as_ptr(),
                fragment.len() - 1,
                color.unwrap_or(std::ptr::null_mut()),
                color.is_some(),
                alpha.unwrap_or(0),
                alpha.is_some(),
                (&mut error as *mut Option<CallbackFailure>).cast(),
                super::receive_error,
            )
        };
        if let Some(error) = error {
            return Err(error);
        }
        NonNull::new(raw)
            .map(|raw| Arc::new(Self(raw)))
            .ok_or_else(|| super::argument("MeshSpecification construction failed"))
    }
    /// Original same native peer under this immutable specification's lease.
    /// # Safety
    /// Consumer retains via mature SkRef if this borrowed pointer escapes.
    pub unsafe fn native_handle(&self) -> *mut c_void {
        self.0.as_ptr()
    }
    pub(super) fn stride(&self) -> usize {
        unsafe { native_hwui_mesh_spec_stride(self.0.as_ptr()) }
    }
}
