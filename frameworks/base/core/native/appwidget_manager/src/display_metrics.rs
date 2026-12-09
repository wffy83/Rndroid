// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppWidget's TypedValue consumer on its constructor-captured SAME metrics object.
use crate::native_appwidget_manager_client::provider_info::DisplayMetrics;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use crate::native_display_metrics::DisplayMetricsObject;
use native_handler_runtime::CallbackFailure;

/// Same Resources.getDisplayMetrics object, not freshly fetched ResourcesImpl metrics.
pub struct AppWidgetDisplayMetrics(DisplayMetricsObject);
impl AppWidgetDisplayMetrics {
    /// Retains the actual constructor getter result without a metrics snapshot.
    pub fn new(original: DisplayMetricsObject) -> Self { Self(original) }
}
impl DisplayMetrics for AppWidgetDisplayMetrics {
    fn dimension_pixel_size(&self, packed: i32) -> Result<i32, CallbackFailure> {
        use native_framework_resources::typed_value;
        let data = packed as u32;
        let value = typed_value::complex_to_float(data);
        let unit = data & 0xf;
        // Actual provider cache/resource dimensions use DP/PX. A future SP
        // reaches the same object's FontScaleConverter before scaledDensity;
        // that field is not paired, so do not replace it with linear scaling.
        if unit == 2 {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "AppWidget SP dimension requires the captured DisplayMetrics FontScaleConverter")));
        }
        let density = if unit == 1 { self.0.fields().density } else { 0.0 };
        let xdpi = if (3..=5).contains(&unit) { self.0.fields().xdpi } else { 0.0 };
        let pixels = typed_value::apply_dimension_without_font_converter(unit, value, density, 0.0, xdpi);
        Ok(typed_value::complex_to_dimension_pixel_size(data, pixels))
    }
}
