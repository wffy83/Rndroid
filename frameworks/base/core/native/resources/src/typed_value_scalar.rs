// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.util.TypedValue scalar operations shared with its Framework owner.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_sdk;


/// Decodes the signed fixed-point mantissa using TypedValue's four radix multipliers.
pub fn complex_to_float(data: u32) -> f32 {
    const RADIX: [f32; 4] = [
        1.0 / 256.0,
        1.0 / 32_768.0,
        1.0 / 8_388_608.0,
        1.0 / 2_147_483_648.0,
    ];
    (data as i32 & !0xff) as f32 * RADIX[((data >> 4) & 3) as usize]
}

/// Original private createComplex validation, before packing the signed mantissa.
fn create_complex(mantissa: i32, radix: i32)
    -> Result<u32, native_handler_runtime::CallbackFailure> {
    if !(-0x800000..0x800000).contains(&mantissa) {
        return Err(native_throwable_sdk::illegal_argument_message(Some(&format!(
            "Magnitude of mantissa is too large: {mantissa}").to_utf16_vec())));
    }
    if !(0..=3).contains(&radix) {
        return Err(native_throwable_sdk::illegal_argument_message(Some(&format!(
            "Invalid radix: {radix}").to_utf16_vec())));
    }
    Ok(((mantissa as u32 & 0xffffff) << 8) | ((radix as u32) << 4))
}

/// Original intToComplex, preserving the signed 24-bit range and its error message.
pub fn int_to_complex(value: i32) -> Result<u32, native_handler_runtime::CallbackFailure> {
    if !(-0x800000..0x800000).contains(&value) {
        return Err(native_throwable_sdk::illegal_argument_message(Some(&format!(
            "Magnitude of the value is too large: {value}").to_utf16_vec())));
    }
    create_complex(value, 0)
}

/// Original floatToComplex, with Math.round ties toward positive infinity,
/// NaN narrowing to zero and the original nested validation failure.
#[allow(clippy::manual_range_contains)] // The two AOSP comparisons deliberately permit NaN.
pub fn float_to_complex(value: f32) -> Result<u32, native_handler_runtime::CallbackFailure> {
    use native_throwable_sdk::{illegal_argument_message, illegal_argument_message_cause,
        has_catch_membership, retained_cause, CatchMembership};
    if value < -8_388_608.0_f32 - 0.5 || value >= 8_388_608.0_f32 - 0.5 {
        return Err(illegal_argument_message(Some(&format!(
            "Magnitude of the value is too large: {}", native_float_sdk::to_string(value))
            .to_utf16_vec())));
    }
    let (mantissa, radix) = if value == (value as i32) as f32 { (value as i32, 0) }
    else {
        let absolute = value.abs();
        let (scale, radix) = if absolute < 1.0 { (8_388_608.0_f32, 3) }
            else if absolute < 256.0 { (32_768.0, 2) }
            else if absolute < 65_536.0 { (128.0, 1) } else { (1.0, 0) };
        let scaled = value * scale;
        // Exact f32->f64 widening avoids a second f32 rounding at half boundaries.
        (((f64::from(scaled) + 0.5).floor()) as i32, radix)
    };
    create_complex(mantissa, radix).map_err(|original| {
        // A failure constructing the IAE (e.g. OOME) is outside that Java catch.
        if !has_catch_membership(&original, CatchMembership::IllegalArgument) { return original; }
        let Some(cause) = retained_cause(&original) else { return original; };
        illegal_argument_message_cause(Some(&format!(
            "Unable to convert value to complex: {}", native_float_sdk::to_string(value))
            .to_utf16_vec()), cause)
    })
}

fn validate_dimension_units(units: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
    if (0..=5).contains(&units) { return Ok(()); }
    Err(native_throwable_sdk::illegal_argument_message(Some(&format!(
        "Must be a valid COMPLEX_UNIT_*: {units}").to_utf16_vec())))
}

/// Original integer createComplexDimension: validate units before the value.
pub fn create_complex_dimension_int(value: i32, units: i32)
    -> Result<u32, native_handler_runtime::CallbackFailure> {
    validate_dimension_units(units)?;
    Ok(int_to_complex(value)? | units as u32)
}

/// Original floating createComplexDimension: validate units before the value.
pub fn create_complex_dimension(value: f32, units: i32)
    -> Result<u32, native_handler_runtime::CallbackFailure> {
    validate_dimension_units(units)?;
    Ok(float_to_complex(value)? | units as u32)
}

/// TypedValue.complexToDimensionPixelSize after the original metrics conversion.
/// Nonzero dimensions that round to zero retain the sign of the unscaled value.
pub fn complex_to_dimension_pixel_size(data: u32, pixels: f32) -> i32 {
    let result = if pixels >= 0.0 {
        pixels + 0.5
    } else {
        pixels - 0.5
    } as i32;
    if result != 0 {
        return result;
    }
    let value = complex_to_float(data);
    if value == 0.0 {
        0
    } else if value > 0.0 {
        1
    } else {
        -1
    }
}

/// TypedValue.complexToFraction, including zero for an unknown unit.
pub fn complex_to_fraction(data: u32, base: f32, parent_base: f32) -> f32 {
    match data & 0xf {
        0 => complex_to_float(data) * base,
        1 => complex_to_float(data) * parent_base,
        _ => 0.0,
    }
}

/// TypedValue.applyDimension when the owning metrics have no FontScaleConverter.
/// Callers must supply the actual ResourcesImpl metrics, not infer them from configuration.
pub fn apply_dimension_without_font_converter(
    unit: u32,
    value: f32,
    density: f32,
    scaled_density: f32,
    xdpi: f32,
) -> f32 {
    apply_dimension_from_readers(unit, value, || density, || scaled_density, || xdpi)
}

fn apply_dimension_from_readers(unit: u32, value: f32,
    density: impl FnOnce() -> f32, scaled_density: impl FnOnce() -> f32,
    xdpi: impl FnOnce() -> f32) -> f32 {
    match unit {
        0 => value,
        1 => value * density(),
        2 => value * scaled_density(),
        3 => value * xdpi() * (1.0 / 72.0),
        4 => value * xdpi(),
        5 => value * xdpi() * (1.0 / 25.4),
        _ => 0.0,
    }
}

/// Why a TypedValue conversion could not execute on the current Native path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoercionError {
    /// The original unit-string array access has no entry at this index. The
    /// Framework owner projects this into ArrayIndexOutOfBoundsException.
    InvalidComplexUnit {
        /// Index selected from the packed complex value.
        unit: u32,
        /// Number of entries in the original unit-string array.
        unit_count: u32,
    },
}

impl std::fmt::Display for CoercionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "TypedValue unit-string array access: {self:?}")
    }
}
impl std::error::Error for CoercionError {}
/// Original applyDimension over actual captured metrics fields. A non-null
/// converter returns to its one Frame owner; SDKs never link its algorithm/tables.
pub fn apply_dimension(unit: u32, value: f32,
    metrics: &native_display_metrics_value::DisplayMetrics)
    -> Result<f32, native_handler_runtime::CallbackFailure> {
    if unit != 2 || metrics.font_scale_converter.is_none() {
        return Ok(apply_dimension_without_font_converter(unit, value,
            metrics.density, metrics.scaled_density, metrics.xdpi));
    }
    extern "C" {
        fn native_typed_value_apply_dimension(unit: i32, value: f32,
            metrics: *const native_display_metrics_value::wire::DisplayMetricsWire,
            output: *mut f32) -> *mut std::ffi::c_void;
    }
    let wire = native_display_metrics_value::wire::DisplayMetricsWire::from(metrics);
    let mut output = 0.0;
    let failure = unsafe { native_typed_value_apply_dimension(unit as i32, value, &wire, &mut output) };
    if failure.is_null() { Ok(output) } else {
        Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
    }
}

/// Android 14 TypedValue.coerceToString(type, data), without resource resolution.
/// Floating point text comes from the same original Float SDK formatter, not Rust's formatter.
pub fn coerce_to_string(data_type: u8, data: u32) -> Result<Option<String>, CoercionError> {
    let value = match data_type {
        0x01 => format!("@{}", data as i32),
        0x02 => format!("?{}", data as i32),
        0x04 => native_float_sdk::to_string(f32::from_bits(data)),
        0x05 => complex_string(data, complex_to_float(data),
            &["px", "dip", "sp", "pt", "in", "mm"] )?,
        0x06 => complex_string(data, complex_to_float(data) * 100.0, &["%", "%p"] )?,
        0x11 => format!("0x{data:x}"),
        0x12 => if data != 0 { "true" } else { "false" }.to_owned(),
        0x1c..=0x1f => format!("#{data:x}"),
        0x10..=0x1f => (data as i32).to_string(),
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn complex_string(data: u32, value: f32, units: &[&str]) -> Result<String, CoercionError> {
    // Java evaluates Float.toString before the subsequent array access.
    let mut text = native_float_sdk::to_string(value);
    let unit = data & 0xf;
    let suffix = units.get(unit as usize).ok_or(CoercionError::InvalidComplexUnit {
        unit, unit_count: units.len() as u32,
    })?;
    text.push_str(suffix);
    Ok(text)
}

/// TypedValue.toString for the same resolved scalar and pool facts. Used by the
/// original StrictMode resource-mismatch and bad-dimension exception sites.
pub fn describe(data_type: u32, data: u32, string: Option<&str>, asset_cookie: i32,
    resource_id: u32) -> String {
    let mut text = format!("TypedValue{{t=0x{data_type:x}/d=0x{data:x}");
    if data_type == 3 {
        text.push_str(" \"");
        text.push_str(string.unwrap_or("<null>"));
        text.push('"');
    }
    if asset_cookie != 0 { text.push_str(&format!(" a={asset_cookie}")); }
    if resource_id != 0 { text.push_str(&format!(" r=0x{resource_id:x}")); }
    text.push('}');
    text
}
