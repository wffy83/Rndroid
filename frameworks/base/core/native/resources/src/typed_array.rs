// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TypedArray operations reached by resource inflation, with resource loading left in ResourcesImpl.
#[cfg(native_framework_libcore)]
use crate::native_activity_info_config;
use super::PackageResourcesError;

/// Numeric TypedArray entry exposed through an internal synchronous C boundary.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct AttributeValue {
    /// Original TypedValue type.
    pub data_type: u32,
    /// Original TypedValue data bits.
    pub data: u32,
    /// AssetManager's native configuration mask, before ActivityInfo conversion.
    pub native_configurations: u32,
}

/// Nulls every TYPE_ATTRIBUTE before getters; retains a row only for nonzero theme IDs.
pub fn extract_theme_attrs(values: &mut [AttributeValue]) -> Option<Vec<u32>> {
    let mut attrs: Option<Vec<u32>> = None;
    let length = values.len();
    for (index, value) in values.iter_mut().enumerate() {
        if value.data_type != 2 {
            continue;
        }
        value.data_type = 0;
        if value.data != 0 {
            attrs.get_or_insert_with(|| vec![0; length])[index] = value.data;
        }
    }
    attrs
}

/// TypedArray.getChangingConfigurations excludes entries nulled by extractThemeAttrs.
pub fn changing_configurations(values: &[AttributeValue]) -> u32 {
    values
        .iter()
        .filter(|value| value.data_type != 0)
        .fold(0, |flags, value| {
            flags | native_activity_info_config::from_native(value.native_configurations)
        })
}

/// TypedArray.getColor; string-typed resources load through the original ResourcesImpl callback.
pub fn get_color(
    value: AttributeValue,
    fallback: u32,
    load_complex_color: impl FnOnce() -> Result<u32, PackageResourcesError>,
) -> Result<u32, PackageResourcesError> {
    match value.data_type {
        0 => Ok(fallback),
        0x10..=0x1f => Ok(value.data),
        3 => load_complex_color(),
        kind => Err(PackageResourcesError::Bridge(format!(
            "TypedArray cannot convert type 0x{kind:x} to color"
        ))),
    }
}

/// TypedArray.getFloat's numeric/default branch; no silent default on failed coercion.
pub fn get_float(value: AttributeValue, fallback: f32) -> Result<f32, PackageResourcesError> {
    match value.data_type {
        0 => Ok(fallback),
        4 => Ok(f32::from_bits(value.data)),
        0x10..=0x1f => Ok(value.data as i32 as f32),
        kind => Err(PackageResourcesError::Bridge(format!(
            "TypedArray.getFloat coercion and StrictMode for type 0x{kind:x} are not implemented"
        ))),
    }
}

/// TypedArray.getFraction rejects non-fractions rather than coercing them.
pub fn get_fraction(
    value: AttributeValue,
    base: i32,
    parent_base: i32,
    fallback: f32,
) -> Result<f32, PackageResourcesError> {
    match value.data_type {
        0 => Ok(fallback),
        6 => Ok(super::typed_value::complex_to_fraction(
            value.data,
            base as f32,
            parent_base as f32,
        )),
        kind => Err(PackageResourcesError::Bridge(format!(
            "TypedArray cannot convert type 0x{kind:x} to fraction"
        ))),
    }
}

/// TypedArray.getDimension preserves floating-point pixels using the owner's actual metrics.
pub fn get_dimension(
    value: AttributeValue,
    fallback: f32,
    apply_dimension: impl FnOnce(u32, f32) -> Result<f32, PackageResourcesError>,
) -> Result<f32, PackageResourcesError> {
    match value.data_type {
        0 => Ok(fallback),
        5 => apply_dimension(
            value.data & 0xf,
            super::typed_value::complex_to_float(value.data),
        ),
        kind => Err(PackageResourcesError::Bridge(format!(
            "TypedArray cannot convert type 0x{kind:x} to dimension"
        ))),
    }
}

/// TypedArray.getDimensionPixelSize rounds signed pixels and preserves nonzero dimensions.
pub fn get_dimension_pixel_size(
    value: AttributeValue,
    fallback: i32,
    apply_dimension: impl FnOnce(u32, f32) -> Result<f32, PackageResourcesError>,
) -> Result<i32, PackageResourcesError> {
    match value.data_type {
        0 => Ok(fallback),
        5 => Ok(super::typed_value::complex_to_dimension_pixel_size(
            value.data,
            apply_dimension(
                value.data & 0xf,
                super::typed_value::complex_to_float(value.data),
            )?,
        )),
        kind => Err(PackageResourcesError::Bridge(format!(
            "TypedArray cannot convert type 0x{kind:x} to dimension"
        ))),
    }
}

/// TypedArray.getDimensionPixelOffset truncates using the originating ResourcesImpl metrics.
pub fn get_dimension_pixel_offset(
    value: AttributeValue,
    fallback: i32,
    apply_dimension: impl FnOnce(u32, f32) -> Result<f32, PackageResourcesError>,
) -> Result<i32, PackageResourcesError> {
    match value.data_type {
        0 => Ok(fallback),
        5 => Ok(apply_dimension(
            value.data & 0xf,
            super::typed_value::complex_to_float(value.data),
        )? as i32),
        kind => Err(PackageResourcesError::Bridge(format!(
            "TypedArray cannot convert type 0x{kind:x} to dimension"
        ))),
    }
}

/// TypedArray.getInt's numeric/default branch; resource-mismatch coercion remains explicit.
pub fn get_int(value: AttributeValue, fallback: i32) -> Result<i32, PackageResourcesError> {
    match value.data_type {
        0 => Ok(fallback),
        0x10..=0x1f => Ok(value.data as i32),
        kind => Err(PackageResourcesError::Bridge(format!(
            "TypedArray.getInt coercion and StrictMode for type 0x{kind:x} are not implemented"
        ))),
    }
}

/// TypedArray.getBoolean's numeric/default branch, before any string coercion.
pub fn get_boolean(value: AttributeValue, fallback: bool) -> Result<bool, PackageResourcesError> {
    match value.data_type {
        0 => Ok(fallback),
        0x10..=0x1f => Ok(value.data != 0),
        kind => Err(PackageResourcesError::Bridge(format!(
            "TypedArray.getBoolean coercion and StrictMode for type 0x{kind:x} are not implemented"
        ))),
    }
}
