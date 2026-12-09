// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! core/java/android/util/TypedValue.java. The Framework owns the original
//! mutable value, arbitrary CharSequence alias and density/font conversions.
//! Scalar encodings are reused from the existing resource scalar implementation.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_typed_value_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_spannable;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_display_metrics::DisplayMetricsObject;
use native_display_metrics_value::DisplayMetrics;
use native_handler_runtime::CallbackFailure;

#[cfg(native_framework_libcore)]
use crate::native_framework_resources::typed_value;
#[cfg(not(native_framework_libcore))]
use native_framework_resources::typed_value;

/// Original TypedValue.TYPE_NULL.
pub const TYPE_NULL: i32 = 0x00;
/// Original TypedValue.TYPE_REFERENCE.
pub const TYPE_REFERENCE: i32 = 0x01;
/// Original TypedValue.TYPE_ATTRIBUTE.
pub const TYPE_ATTRIBUTE: i32 = 0x02;
/// Original TypedValue.TYPE_STRING.
pub const TYPE_STRING: i32 = 0x03;
/// Original TypedValue.TYPE_FLOAT.
pub const TYPE_FLOAT: i32 = 0x04;
/// Original TypedValue.TYPE_DIMENSION.
pub const TYPE_DIMENSION: i32 = 0x05;
/// Original TypedValue.TYPE_FRACTION.
pub const TYPE_FRACTION: i32 = 0x06;
/// Original TypedValue.TYPE_FIRST_INT.
pub const TYPE_FIRST_INT: i32 = 0x10;
/// Original TypedValue.TYPE_INT_DEC.
pub const TYPE_INT_DEC: i32 = 0x10;
/// Original TypedValue.TYPE_INT_HEX.
pub const TYPE_INT_HEX: i32 = 0x11;
/// Original TypedValue.TYPE_INT_BOOLEAN.
pub const TYPE_INT_BOOLEAN: i32 = 0x12;
/// Original TypedValue.TYPE_FIRST_COLOR_INT.
pub const TYPE_FIRST_COLOR_INT: i32 = 0x1c;
/// Original TypedValue.TYPE_INT_COLOR_ARGB8.
pub const TYPE_INT_COLOR_ARGB8: i32 = 0x1c;
/// Original TypedValue.TYPE_INT_COLOR_RGB8.
pub const TYPE_INT_COLOR_RGB8: i32 = 0x1d;
/// Original TypedValue.TYPE_INT_COLOR_ARGB4.
pub const TYPE_INT_COLOR_ARGB4: i32 = 0x1e;
/// Original TypedValue.TYPE_INT_COLOR_RGB4.
pub const TYPE_INT_COLOR_RGB4: i32 = 0x1f;
/// Original TypedValue.TYPE_LAST_COLOR_INT.
pub const TYPE_LAST_COLOR_INT: i32 = 0x1f;
/// Original TypedValue.TYPE_LAST_INT.
pub const TYPE_LAST_INT: i32 = 0x1f;
/// Original TypedValue.COMPLEX_UNIT_SHIFT.
pub const COMPLEX_UNIT_SHIFT: i32 = 0;
/// Original TypedValue.COMPLEX_UNIT_MASK.
pub const COMPLEX_UNIT_MASK: i32 = 0xf;
/// Original TypedValue.COMPLEX_UNIT_PX.
pub const COMPLEX_UNIT_PX: i32 = 0;
/// Original TypedValue.COMPLEX_UNIT_DIP.
pub const COMPLEX_UNIT_DIP: i32 = 1;
/// Original TypedValue.COMPLEX_UNIT_SP.
pub const COMPLEX_UNIT_SP: i32 = 2;
/// Original TypedValue.COMPLEX_UNIT_PT.
pub const COMPLEX_UNIT_PT: i32 = 3;
/// Original TypedValue.COMPLEX_UNIT_IN.
pub const COMPLEX_UNIT_IN: i32 = 4;
/// Original TypedValue.COMPLEX_UNIT_MM.
pub const COMPLEX_UNIT_MM: i32 = 5;
/// Original TypedValue.COMPLEX_UNIT_FRACTION.
pub const COMPLEX_UNIT_FRACTION: i32 = 0;
/// Original TypedValue.COMPLEX_UNIT_FRACTION_PARENT.
pub const COMPLEX_UNIT_FRACTION_PARENT: i32 = 1;
/// Original TypedValue.COMPLEX_RADIX_SHIFT.
pub const COMPLEX_RADIX_SHIFT: i32 = 4;
/// Original TypedValue.COMPLEX_RADIX_MASK.
pub const COMPLEX_RADIX_MASK: i32 = 0x3;
/// Original TypedValue.COMPLEX_RADIX_23p0.
pub const COMPLEX_RADIX_23P0: i32 = 0;
/// Original TypedValue.COMPLEX_RADIX_16p7.
pub const COMPLEX_RADIX_16P7: i32 = 1;
/// Original TypedValue.COMPLEX_RADIX_8p15.
pub const COMPLEX_RADIX_8P15: i32 = 2;
/// Original TypedValue.COMPLEX_RADIX_0p23.
pub const COMPLEX_RADIX_0P23: i32 = 3;
/// Original TypedValue.COMPLEX_MANTISSA_SHIFT.
pub const COMPLEX_MANTISSA_SHIFT: i32 = 8;
/// Original TypedValue.COMPLEX_MANTISSA_MASK.
pub const COMPLEX_MANTISSA_MASK: i32 = 0xffffff;
/// Original TypedValue.DATA_NULL_UNDEFINED.
pub const DATA_NULL_UNDEFINED: i32 = 0;
/// Original TypedValue.DATA_NULL_EMPTY.
pub const DATA_NULL_EMPTY: i32 = 1;
/// Original TypedValue.DENSITY_DEFAULT.
pub const DENSITY_DEFAULT: i32 = 0;
/// Original TypedValue.DENSITY_NONE.
pub const DENSITY_NONE: i32 = 0xffff;

pub use typed_value::{complex_to_float, complex_to_fraction,
    int_to_complex, float_to_complex, create_complex_dimension, create_complex_dimension_int};

/// The original mutable value. No resource lookup, owner cache or identity slot.
///
/// Holding table: string / member, same native CharSequence / actual arbitrary
/// UTF-16 text and spans, shared by setTo and coerceToString / assignment or value
/// destruction; returned TextLease independently retains that same text data.
/// No process/thread/IPC/resource-finalizer duties belong to this value.
#[cfg(target_os = "android")]
pub struct TypedValue {
    /// Original public type discriminator.
    pub data_type: i32,
    /// Original nullable CharSequence; retains the same buffer/spans, never a flattening.
    pub string: Option<crate::native_spannable::TextRef>,
    /// Original signed 32-bit payload, also used as raw float bits.
    pub data: i32,
    /// Original string asset cookie, including -1 for XML strings.
    pub asset_cookie: i32,
    /// Original resolved resource identifier.
    pub resource_id: i32,
    /// Original configuration mask, initialized to -1.
    pub changing_configurations: i32,
    /// Original resource density; constructor initializes to DENSITY_DEFAULT.
    pub density: i32,
    /// Original style/layout source identifier.
    pub source_resource_id: i32,
}
#[cfg(target_os = "android")]
impl Default for TypedValue {
    fn default() -> Self { Self::new() }
}
#[cfg(target_os = "android")]
impl TypedValue {
    /// Original implicit no-argument constructor and field initializers.
    pub fn new() -> Self {
        Self { data_type: TYPE_NULL, string: None, data: 0, asset_cookie: 0, resource_id: 0,
            changing_configurations: -1, density: DENSITY_DEFAULT, source_resource_id: 0 }
    }
    /// Original getFloat ignores the type discriminator and reads raw bits.
    pub fn get_float(&self) -> f32 { f32::from_bits(self.data as u32) }
    /// Original inclusive color discriminator test.
    pub fn is_color_type(&self) -> bool {
        (TYPE_FIRST_COLOR_INT..=TYPE_LAST_COLOR_INT).contains(&self.data_type)
    }
    /// Original getComplexUnit/getUnitFromComplexDimension mask.
    pub fn get_complex_unit(&self) -> i32 { get_unit_from_complex_dimension(self.data) }
    /// Original getDimension, with no type check or size rounding.
    pub fn get_dimension(&self, metrics: &DisplayMetricsObject) -> f32 {
        complex_to_dimension(self.data as u32, metrics)
    }
    /// Original getFraction, with no type check.
    pub fn get_fraction(&self, base: f32, parent_base: f32) -> f32 {
        complex_to_fraction(self.data as u32, base, parent_base)
    }
    /// Original coerceToString returns the SAME nullable CharSequence for TYPE_STRING.
    pub fn coerce_to_string(&self) -> Result<Option<crate::native_spannable::TextLease>, CallbackFailure> {
        if self.data_type == TYPE_STRING { return Ok(self.string.as_ref().map(|s| s.rooted())); }
        Ok(coerce_to_string(self.data_type, self.data)?.map(|units|
            crate::native_spannable::PlainText::from_owned(units).rooted()))
    }
    /// Original setTo deliberately leaves changingConfigurations and sourceResourceId alone.
    /// The replaced text is returned for retirement after any caller-owned field guard ends.
    pub fn set_to(&mut self, other: &Self) -> Option<crate::native_spannable::TextRef> {
        self.data_type = other.data_type;
        let old = std::mem::replace(&mut self.string, other.string.clone());
        self.data = other.data;
        self.asset_cookie = other.asset_cookie;
        self.resource_id = other.resource_id;
        self.density = other.density;
        old
    }
    /// Original StringBuilder diagnostic, preserving arbitrary UTF-16 and its
    /// exact length/charAt callback and allocation/validation failure order.
    /// The caller supplies its original field mutex so no value guard spans text
    /// callbacks; subsequent assetCookie/resourceId reads see actual reentrant writes.
    pub fn to_string(value: &std::sync::Mutex<Self>) -> Result<std::sync::Arc<Vec<u16>>, CallbackFailure> {
        use native_core_oj::native_string_builder::{StringBuilder, AppendError};
        let builder = StringBuilder::new().map_err(builder_failure)?;
        let data_type = value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).data_type;
        let data = value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).data;
        builder.append_utf16(Some(&format!("TypedValue{{t=0x{:x}/d=0x{:x}",
            data_type as u32, data as u32).to_utf16_vec())).map_err(builder_failure)?;
        let is_string = value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).data_type == TYPE_STRING;
        if is_string {
            builder.append_utf16(Some(&[32, 34])).map_err(builder_failure)?;
            let string = value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).string.clone();
            match string {
                None => builder.append_utf16(Some(&"<null>".to_utf16_vec())).map_err(builder_failure)?,
                Some(text) => {
                    let text = text.text();
                    // append(CharSequence) evaluates length before its ranged
                    // overload evaluates it again. Core also preserves the repeated
                    // charAt when its Latin-1 storage inflates to UTF-16.
                    let end = text.len()?;
                    builder.append_sequence([0, end], || text.len(), |i| text.char_at(i))
                        .map_err(|error| match error {
                            AppendError::Callback(error) => error,
                            AppendError::Carrier(error) => builder_failure(error),
                        })?;
                }
            }
            builder.append_utf16(Some(&[34])).map_err(builder_failure)?;
        }
        let cookie = value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).asset_cookie;
        if cookie != 0 {
            builder.append_utf16(Some(&format!(" a={cookie}").to_utf16_vec()))
                .map_err(builder_failure)?;
        }
        let resource = value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).resource_id;
        if resource != 0 {
            builder.append_utf16(Some(&format!(" r=0x{:x}", resource as u32).to_utf16_vec()))
                .map_err(builder_failure)?;
        }
        builder.append_utf16(Some(&[125])).map_err(builder_failure)?;
        builder.string_value().map_err(builder_failure)
    }

}

#[cfg(target_os = "android")]
fn builder_failure(error: native_core_oj::native_string_builder::Error) -> CallbackFailure {
    use native_core_oj::native_string_builder::Error;
    match error {
        Error::Allocation(message) => native_throwable_sdk::out_of_memory_message(
            message.as_ref().map(|s| s.to_utf16_vec()).as_deref()),
        Error::StringBounds(message) => native_throwable_sdk::string_index_out_of_bounds_message(
            Some(&message.to_utf16_vec())),
        Error::Bounds(message) => native_throwable_sdk::index_out_of_bounds_message(Some(&message.to_utf16_vec())),
        Error::NegativeSize(size) => native_throwable_sdk::negative_array_size_message(
            Some(&size.to_string().to_utf16_vec())),
        Error::ArrayBounds { length, index } => native_throwable_sdk::array_index_out_of_bounds_message(
            Some(&format!("length={length}; index={index}").to_utf16_vec())),
    }
}

/// Original packed-unit extraction, independent of the type discriminator.
pub fn get_unit_from_complex_dimension(data: i32) -> i32 { data & COMPLEX_UNIT_MASK }

/// Original static coerceToString, including full signed discriminator width.
/// Float formatting and complex units use the existing shared scalar operations.
pub fn coerce_to_string(data_type: i32, data: i32) -> Result<Option<Vec<u16>>, CallbackFailure> {
    if !(0..=255).contains(&data_type) { return Ok(None); }
    typed_value::coerce_to_string(data_type as u8, data as u32)
        .map(|text| text.map(|s| s.to_utf16_vec())).map_err(|error| match error {
            typed_value::CoercionError::InvalidComplexUnit { unit, unit_count } =>
                native_throwable_sdk::array_index_out_of_bounds_message(Some(
                    &format!("length={unit_count}; index={unit}").to_utf16_vec())),
        })
}

/// Original TypedValue.complexToFloat for SDK consumers.
// API: M:android.util.TypedValue#complexToFloat(int)
#[cfg(native_framework_libcore)]
#[no_mangle]
pub extern "C" fn native_typed_value_sdk_complex_to_float(data: u32) -> f32 {
    complex_to_float(data)
}

/// Original complexToDimension.
pub fn complex_to_dimension(data: u32, metrics: &DisplayMetricsObject) -> f32 {
    apply_dimension(data & 0xf, complex_to_float(data), metrics)
}
/// Original deprecated noisy alias, whose logging had already been removed in AOSP.
pub fn complex_to_dimension_noisy(data: u32, metrics: &DisplayMetricsObject) -> f32 {
    complex_to_dimension(data, metrics)
}
/// Original complexToDimensionPixelOffset uses Java's saturating/truncating float cast.
pub fn complex_to_dimension_pixel_offset(data: u32, metrics: &DisplayMetricsObject) -> i32 {
    complex_to_dimension(data, metrics) as i32
}
/// Original complexToDimensionPixelSize rounds away from zero then preserves nonzero sign.
pub fn complex_to_dimension_pixel_size(data: u32, metrics: &DisplayMetricsObject) -> i32 {
    typed_value::complex_to_dimension_pixel_size(data,
        complex_to_dimension(data, metrics))
}
/// Original discoverable alias of deriveDimension.
pub fn convert_pixels_to_dimension(unit: u32, value: f32, metrics: &DisplayMetricsObject)
    -> Result<f32, CallbackFailure> { derive_dimension(unit, value, metrics) }
/// Original discoverable alias of applyDimension.
pub fn convert_dimension_to_pixels(unit: u32, value: f32, metrics: &DisplayMetricsObject) -> f32 {
    apply_dimension(unit, value, metrics)
}


/// Original Factory predicate, with no APP copy of the factory tables or algorithm.
pub fn is_non_linear_font_scaling_active(font_scale: f32) -> bool {
    crate::native_font_scale_converter::is_non_linear_font_scaling_active(font_scale)
}

/// Original applyDimension. Only the selected unit reads the original metrics fields.
/// The converter call and all temporary source releases run outside the metrics lock.
pub fn apply_dimension(unit: u32, value: f32, metrics: &DisplayMetricsObject) -> f32 {
    match unit {
        0 => value,
        1 => value * metrics.fields().density,
        2 => match metrics.font_scale_converter() {
            Some(converter) => {
                let dp = converter.convert_sp_to_dp(value);
                dp * metrics.fields().density
            },
            None => value * metrics.fields().scaled_density,
        },
        3 => value * metrics.fields().xdpi * (1.0 / 72.0),
        4 => value * metrics.fields().xdpi,
        5 => value * metrics.fields().xdpi * (1.0 / 25.4),
        _ => 0.0,
    }
}

/// Original conversion for a caller's already captured field values. The opaque
/// converter source still refers to the same immutable Frame object, never a table copy.
pub fn apply_dimension_value(unit: u32, value: f32, metrics: &DisplayMetrics) -> f32 {
    if unit == 2 {
        if let Some(source) = &metrics.font_scale_converter {
            return crate::native_display_metrics::converter_from_source(source).convert_sp_to_dp(value)
                * metrics.density;
        }
    }
    match unit {
        0 => value,
        1 => value * metrics.density,
        2 => value * metrics.scaled_density,
        3 => value * metrics.xdpi * (1.0 / 72.0),
        4 => value * metrics.xdpi,
        5 => value * metrics.xdpi * (1.0 / 25.4),
        _ => 0.0,
    }
}

/// Original deriveDimension, including zero denominators and the original illegal-unit IAE.
pub fn derive_dimension(unit: u32, pixel_value: f32, metrics: &DisplayMetricsObject)
    -> Result<f32, CallbackFailure> {
    Ok(match unit {
        0 => pixel_value,
        1 => {
            let density = metrics.fields().density;
            if density == 0.0 { return Ok(0.0); }
            pixel_value / metrics.fields().density
        },
        2 => match metrics.font_scale_converter() {
            Some(converter) => converter.convert_dp_to_sp(derive_dimension(1, pixel_value, metrics)?),
            None => {
                let scaled = metrics.fields().scaled_density;
                if scaled == 0.0 { return Ok(0.0); }
                pixel_value / metrics.fields().scaled_density
            },
        },
        3..=5 => {
            let xdpi = metrics.fields().xdpi;
            if xdpi == 0.0 { return Ok(0.0); }
            let pixels = pixel_value / metrics.fields().xdpi;
            match unit { 3 => pixels / (1.0 / 72.0), 4 => pixels, _ => pixels / (1.0 / 25.4) }
        },
        _ => return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Invalid unitToConvertTo {}", unit as i32).to_utf16_vec()))),
    })
}

/// Original public applyDimension SDK entry. PX/unknown units do not dereference
/// nullable metrics; selected units consume only the caller's same-version value wire.
/// # Safety
/// output is writable. For units 1..=5, metrics is null (original NPE) or a live
/// owner-issued wire retaining its opaque converter throughout this synchronous call.
// API: M:android.util.TypedValue#applyDimension(int,float,android.util.DisplayMetrics)
#[no_mangle]
pub unsafe extern "C" fn native_typed_value_apply_dimension(unit: i32, value: f32,
    metrics: *const native_display_metrics_value::wire::DisplayMetricsWire,
    output: *mut f32) -> *mut std::ffi::c_void {
    if output.is_null() { return native_throwable_sdk::null_pointer_failure().into_owned_handle(); }
    let result = match unit {
        0 => value,
        1..=5 => {
            let Some(metrics) = metrics.as_ref() else {
                return native_throwable_sdk::null_pointer_failure().into_owned_handle();
            };
            let metrics = DisplayMetrics::from(metrics);
            apply_dimension_value(unit as u32, value, &metrics)
        },
        _ => 0.0,
    };
    *output = result;
    std::ptr::null_mut()
}
