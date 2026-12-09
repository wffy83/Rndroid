// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow client for DEFAULT_COMPATIBILITY_INFO, not an application compatibility substitute.

#[cfg(not(native_framework_libcore))]
extern crate self as native_default_compatibility_info_client;
#[cfg(not(native_framework_libcore))]
extern crate native_configuration;

use crate::native_configuration::Configuration;
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;
use native_display_metrics_value::DisplayMetrics;
#[cfg(not(native_framework_libcore))]
mod metrics;
#[cfg(native_framework_libcore)]
use crate::native_compatibility_info::metrics;
use metrics::{MetricsExchange, MetricsValues};
mod application;
pub use application::{ApplicationScreenInfo, CompatibilityInfo};

/// Original immutable DEFAULT_COMPATIBILITY_INFO value from the existing shared owner.
/// Its density was captured at class initialization; later DisplayMetrics updates do not alter it.
pub fn default_compatibility_info() -> CompatibilityInfo {
    CompatibilityInfo { compatibility_flags: 4,
        application_density: crate::native_compatibility_info::default_application_density(),
        application_scale: 1.0, application_inverted_scale: 1.0 }
}

#[cfg(native_framework_libcore)]
use crate::native_compatibility_info::native_compatibility_info_set_override_inverted_scale;
extern "C" {
    fn native_compatibility_info_get_override_inverted_scale() -> f32;
    #[cfg(not(native_framework_libcore))] fn native_compatibility_info_set_override_inverted_scale(scale: f32);
    fn native_compatibility_info_apply_default_metrics(
        width: *mut i32, height: *mut i32, noncompat_width: i32, noncompat_height: i32,
    );
    fn native_compatibility_info_apply_default_configuration(display_density: i32, density: *mut i32);
    fn native_compatibility_info_apply_default_metrics_if_needed(
        metrics: *mut MetricsExchange, apply_to_size: bool,
    );
    fn native_compatibility_info_compute_compatible_scaling(
        width: i32, height: i32, density: f32,
        new_width: *mut i32, new_height: *mut i32,
    ) -> f32;
}

/// Original getOverrideInvertedScale reads the process-shared class field.
/// A caller needing several reads must not cache this value across them.
pub fn override_inverted_scale() -> f32 {
    unsafe { native_compatibility_info_get_override_inverted_scale() }
}

/// ApplicationThread.bindApplication writes the same process override before H enqueue.
pub fn update_override_scale(info: &CompatibilityInfo) {
    let scale = if info.compatibility_flags & 32 != 0 {
        info.application_inverted_scale
    } else { 1.0 };
    #[cfg(native_framework_libcore)]
    native_compatibility_info_set_override_inverted_scale(scale);
    #[cfg(not(native_framework_libcore))]
    unsafe { native_compatibility_info_set_override_inverted_scale(scale) };
}

/// API-34 `CompatibilityInfo.applyOverrideScaleIfNeeded(Configuration)`. Read the
/// process-wide override from its existing shared owner; the original checks for an
/// override and then reads the float again when applying it. Window bounds scale by
/// their width and height independently, rather than rounding all four edges.
pub fn apply_override_scale_if_needed(configuration: &mut Configuration) {
    if let Some(scale)=configuration_override_scale_if_needed(){scale_configuration(scale,configuration);}
}

/// Original hasOverrideScale/getOverrideInvertedScale evaluation for one Configuration.
/// The caller may then visit only its actual scalar/Rect fields with scale_configuration.
pub fn configuration_override_scale_if_needed()->Option<f32>{
    if unsafe{native_compatibility_info_get_override_inverted_scale()} == 1.0{return None;}
    Some(unsafe{native_compatibility_info_get_override_inverted_scale()})
}

/// Original scaleConfiguration field algorithm, shared only by this same
/// CompatibilityInfo owner's Configuration and MergedConfiguration overloads.
pub fn scale_configuration(scale: f32, configuration: &mut Configuration) {
    configuration.density_dpi = (configuration.density_dpi as f32 * scale + 0.5) as i32;
    macro_rules! scale_bounds {
        ($bounds:expr) => {{
            let bounds = &mut $bounds;
            let width = bounds.width();
            let height = bounds.height();
            bounds.left = (bounds.left as f32 * scale + 0.5) as i32;
            bounds.top = (bounds.top as f32 * scale + 0.5) as i32;
            bounds.right = bounds.left.wrapping_add((width as f32 * scale + 0.5) as i32);
            bounds.bottom = bounds.top.wrapping_add((height as f32 * scale + 0.5) as i32);
        }};
    }
    scale_bounds!(configuration.window.bounds);
    scale_bounds!(configuration.window.max_bounds);
    if let Some(bounds) = &mut configuration.window.app_bounds {
        scale_bounds!(*bounds);
    }
}

/// Applies original default compatibility, observing the shared process override each time.
pub fn apply_to_display_metrics(metrics: &mut DisplayMetrics) {
    // SAFETY: Borrowed disjoint fields stay live throughout the synchronous owner operation.
    unsafe {
        native_compatibility_info_apply_default_metrics(
            &mut metrics.width_pixels, &mut metrics.height_pixels,
            metrics.noncompat.0, metrics.noncompat.1,
        );
    }
}

/// Applies original default compatibility to the caller's temporary Configuration value.
pub fn apply_to_configuration(display_density: i32, configuration: &mut Configuration) {
    // SAFETY: This field is exclusively borrowed for the duration of the owner call.
    unsafe {
        native_compatibility_info_apply_default_configuration(
            display_density, &mut configuration.density_dpi,
        );
    }
}

/// Applies only the process override for DEFAULT_COMPATIBILITY_INFO, as used by DisplayInfo.
/// Unlike apply_to_display_metrics, no override means no change, including to pixel dimensions.
pub fn apply_display_metrics_if_needed(metrics: &mut DisplayMetrics, apply_to_size: bool) {
    let original = metrics.noncompat;
    let mut exchange = MetricsExchange {
        current: MetricsValues { width: metrics.width_pixels, height: metrics.height_pixels,
            density_dpi: metrics.density_dpi, density: metrics.density,
            scaled_density: metrics.scaled_density, xdpi: metrics.xdpi, ydpi: metrics.ydpi },
        noncompat: MetricsValues { width: original.0, height: original.1,
            density_dpi: original.2, density: original.3, scaled_density: original.4,
            xdpi: original.5, ydpi: original.6 },
    };
    // SAFETY: Stack-owned C fields are exclusively borrowed and are not retained by the owner.
    unsafe { native_compatibility_info_apply_default_metrics_if_needed(&mut exchange, apply_to_size) };
    metrics.width_pixels = exchange.current.width;
    metrics.height_pixels = exchange.current.height;
    metrics.density_dpi = exchange.current.density_dpi;
    metrics.density = exchange.current.density;
    metrics.scaled_density = exchange.current.scaled_density;
    metrics.xdpi = exchange.current.xdpi;
    metrics.ydpi = exchange.current.ydpi;
}

/// CompatibilityInfo.computeCompatibleScaling writes only the output metrics' pixel dimensions.
/// The caller supplies the separate retained mDisplayMetrics and mCompatDisplayMetrics values.
pub fn compute_compatible_scaling(metrics: &DisplayMetrics, output: &mut DisplayMetrics) -> f32 {
    let (width, height) = (metrics.noncompat.0, metrics.noncompat.1);
    // SAFETY: Disjoint output fields are exclusively borrowed during the synchronous owner call.
    unsafe {
        native_compatibility_info_compute_compatible_scaling(
            width, height, metrics.density, &mut output.width_pixels, &mut output.height_pixels,
        )
    }
}

