// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original per-application CompatibilityInfo value; inputs are retained ApplicationInfo facts.
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;

use crate::native_configuration::Configuration;

/// The ApplicationInfo screen fields used by the original constructor.
#[derive(Clone, Copy, Debug)]
pub struct ApplicationScreenInfo {
    /// Generated ApplicationInfo.targetSdkVersion.
    pub target_sdk_version: i32,
    /// Generated ApplicationInfo.flags, including the original screen-support bits.
    pub flags: u32,
    /// Generated ApplicationInfo.requiresSmallestWidthDp.
    pub requires_smallest_width_dp: i32,
    /// Generated ApplicationInfo.compatibleWidthLimitDp.
    pub compatible_width_limit_dp: i32,
    /// Generated ApplicationInfo.largestWidthLimitDp.
    pub largest_width_limit_dp: i32,
}

/// Original four Parcelable fields; no process-global default is substituted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompatibilityInfo {
    /// The original screen, resource and override-scale flags.
    pub compatibility_flags: i32,
    /// Original selected application density.
    pub application_density: i32,
    /// Original application scale.
    pub application_scale: f32,
    /// Original reciprocal application scale.
    pub application_inverted_scale: f32,
}

impl CompatibilityInfo {
    /// Original CompatibilityInfo.toString; these are this value's actual fields.
    pub fn to_string_original(&self)->String {
        let mut text=format!("{{{}dpi",self.application_density);
        if self.compatibility_flags&1!=0 {text.push(' ');text.push_str(&native_float_client::to_string(self.application_scale));text.push('x');}
        if self.compatibility_flags&32!=0 {text.push_str(" overrideInvScale=");text.push_str(&native_float_client::to_string(self.application_inverted_scale));}
        if self.compatibility_flags&8!=0 {text.push_str(" resizing");}
        if self.compatibility_flags&2!=0 {text.push_str(" never-compat");}
        if self.compatibility_flags&4!=0 {text.push_str(" always-compat");}
        text.push('}');text
    }

    /// Original supportsScreen predicate, not the process-wide override flag.
    pub fn supports_screen(&self) -> bool { self.compatibility_flags & 8 == 0 }

    /// Same constructor, using ATMS's force mode and selected scale at the real bind point.
    pub fn for_application(info: ApplicationScreenInfo, screen_layout: i32, smallest_width: i32,
        force_compat: bool, override_scale: f32) -> Self {
        // Java initializes the class/default object before invoking this constructor.
        crate::native_compatibility_info::default_application_density();
        let mut flags = if info.target_sdk_version < 26 { 16 } else { 0 };
        if override_scale != 1.0 {
            let inverse = 1.0 / override_scale;
            return Self { compatibility_flags: 4 | 32,
                application_density: (native_display_metrics_value::stable_density() as f32 * inverse + 0.5) as i32,
                application_scale: override_scale, application_inverted_scale: inverse };
        }
        let device_density = native_display_metrics_value::DisplayMetrics::default().density_dpi;
        let mut density = device_density;
        let mut scale = 1.0;
        let mut inverse = 1.0;
        if info.requires_smallest_width_dp != 0 || info.compatible_width_limit_dp != 0
            || info.largest_width_limit_dp != 0 {
            let mut required = if info.requires_smallest_width_dp != 0 {
                info.requires_smallest_width_dp
            } else { info.compatible_width_limit_dp };
            if required == 0 { required = info.largest_width_limit_dp; }
            let compatible = if info.compatible_width_limit_dp != 0 {
                info.compatible_width_limit_dp.max(required)
            } else { required };
            if required > 320 { flags |= 4; }
            else if info.largest_width_limit_dp != 0 && smallest_width > info.largest_width_limit_dp {
                flags |= 8 | 2;
            } else if compatible >= smallest_width { flags |= 4; }
            else if force_compat { flags |= 8; }
        } else {
            let mut size_info = 0;
            let mut any_resizable = false;
            if info.flags & (1 << 11) != 0 {
                size_info |= 8;
                any_resizable = true;
                if !force_compat { size_info |= 32 | 2; }
            }
            if info.flags & (1 << 19) != 0 {
                any_resizable = true;
                if !force_compat { size_info |= 32 | 2; }
            }
            if info.flags & (1 << 12) != 0 {
                any_resizable = true;
                size_info |= 2;
            }
            if force_compat { size_info &= !2; }
            flags |= 8;
            match screen_layout & 15 {
                4 => {
                    if size_info & 32 != 0 { flags &= !8; }
                    if info.flags & (1 << 19) != 0 { flags |= 4; }
                }
                3 => {
                    if size_info & 8 != 0 { flags &= !8; }
                    if info.flags & (1 << 11) != 0 { flags |= 4; }
                }
                _ => {}
            }
            if screen_layout & 0x1000_0000 != 0 {
                if size_info & 2 != 0 { flags &= !8; }
                else if !any_resizable { flags |= 2; }
            } else { flags = (flags & !8) | 4; }
            if info.flags & (1 << 13) == 0 {
                density = 160;
                scale = device_density as f32 / 160.0;
                inverse = 1.0 / scale;
                flags |= 1;
            }
        }
        Self { compatibility_flags: flags, application_density: density,
            application_scale: scale, application_inverted_scale: inverse }
    }

    /// Original applyToConfiguration; the process override remains in its same shared owner.
    pub fn apply_to_configuration(&self, display_density: i32, configuration: &mut Configuration) {
        if unsafe { super::native_compatibility_info_get_override_inverted_scale() } != 1.0 { return; }
        self.apply_configuration_fields(display_density,configuration);
    }

    /// Same applyToConfiguration on actual mutable fields. The process override
    /// is read before borrowing them; the visit performs only original scalar/
    /// Rect calculations and never calls the shared override owner under storage.
    pub fn apply_to_configuration_from_fields(&self,display_density:i32,
        configuration:&dyn crate::native_configuration::ConfigurationFieldAccess)
        ->Result<(),native_handler_runtime::CallbackFailure>{
        if unsafe { super::native_compatibility_info_get_override_inverted_scale() } != 1.0 { return Ok(()); }
        configuration.with_configuration_fields(&mut|configuration|
            self.apply_configuration_fields(display_density,configuration))
    }

    fn apply_configuration_fields(&self,display_density:i32,configuration:&mut Configuration){
        if self.compatibility_flags & 8 != 0 {
            configuration.screen_layout = (configuration.screen_layout & !15) | 2;
            configuration.screen_width_dp = configuration.compat_screen_width_dp;
            configuration.screen_height_dp = configuration.compat_screen_height_dp;
            configuration.smallest_screen_width_dp = configuration.compat_smallest_screen_width_dp;
        }
        configuration.density_dpi = display_density;
        if self.compatibility_flags & 1 != 0 {
            super::scale_configuration(self.application_inverted_scale, configuration);
        }
    }

    /// Original DisplayInfo adjustment: process override first, otherwise only a non-default value.
    pub fn apply_display_metrics_if_needed(&self,
        metrics: &mut native_display_metrics_value::DisplayMetrics, apply_to_size: bool) {
        if unsafe { super::native_compatibility_info_get_override_inverted_scale() } != 1.0 {
            // hasOverrideScale and scaleDisplayMetrics read the process field independently.
            let inverse = unsafe { super::native_compatibility_info_get_override_inverted_scale() };
            Self::scale_display_metrics(metrics, inverse, apply_to_size);
            return;
        }
        let is_default = self.compatibility_flags == 4
            && self.application_density == crate::native_compatibility_info::default_application_density()
            && self.application_scale == 1.0 && self.application_inverted_scale == 1.0;
        if !is_default { self.apply_to_display_metrics(metrics); }
    }

    /// Original per-application metrics adjustment used by ResourcesImpl.updateConfiguration.
    pub fn apply_to_display_metrics(&self, metrics: &mut native_display_metrics_value::DisplayMetrics) {
        if unsafe { super::native_compatibility_info_get_override_inverted_scale() } != 1.0 { return; }
        if self.supports_screen() {
            metrics.width_pixels = metrics.noncompat.0;
            metrics.height_pixels = metrics.noncompat.1;
        } else {
            unsafe { super::native_compatibility_info_compute_compatible_scaling(
                metrics.noncompat.0, metrics.noncompat.1, metrics.density,
                &mut metrics.width_pixels, &mut metrics.height_pixels) };
        }
        if self.compatibility_flags & 1 != 0 {
            Self::scale_display_metrics(metrics, self.application_inverted_scale, true);
        }
    }

    fn scale_display_metrics(metrics: &mut native_display_metrics_value::DisplayMetrics,
        inverse: f32, apply_to_size: bool) {
        metrics.density = metrics.noncompat.3 * inverse;
        metrics.density_dpi = (metrics.noncompat.2 as f32 * inverse + 0.5) as i32;
        metrics.scaled_density = metrics.noncompat.4 * inverse;
        metrics.xdpi = metrics.noncompat.5 * inverse;
        metrics.ydpi = metrics.noncompat.6 * inverse;
        if apply_to_size {
            metrics.width_pixels = (metrics.width_pixels as f32 * inverse + 0.5) as i32;
            metrics.height_pixels = (metrics.height_pixels as f32 * inverse + 0.5) as i32;
        }
    }
}
