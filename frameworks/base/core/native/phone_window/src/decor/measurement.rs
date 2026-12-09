// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Decor's original fixed/minimum window constraints over the same FrameLayout.
use super::*;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use native_framework_resources::typed_value;
use crate::native_typed_value_owner::TypedValue;
use crate::native_view::MeasureSpec;

fn typed_size(value: &Arc<Mutex<TypedValue>>, metrics: &crate::native_display_metrics::DisplayMetricsObject,
    fraction_base: impl FnOnce() -> f32) -> Result<i32, CallbackFailure> {
    let value = value.lock().unwrap_or_else(|e| e.into_inner());
    Ok(match value.data_type {
        5 => crate::native_typed_value_owner::apply_dimension(value.data as u32 & 0xf,
            typed_value::complex_to_float(value.data as u32),metrics) as i32,
        6 => {
            let base = fraction_base();
            typed_value::complex_to_fraction(value.data as u32, base, base) as i32
        },
        _ => 0,
    })
}
impl DecorView {
    pub(super) unsafe fn measure_decor(&self, mut width_spec: i32, mut height_spec: i32,
        source: Option<&crate::native_view::ViewReadLoan<'_>>)
        -> Result<(), CallbackFailure> {
        let resources = self.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let metrics = crate::native_system_resources::display_metrics_for_resources(&resources)
            .map_err(resource_failure)?;
        let orientation_resources = ViewObject::get_resources(self)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let portrait = crate::native_system_resources::reference_configuration(orientation_resources.borrowed_handle())
            .map_err(resource_failure)?.orientation == 1;
        let width_mode = MeasureSpec::mode(width_spec);
        let height_mode = MeasureSpec::mode(height_spec);
        let mut fixed_width = false;
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).apply_floating_horizontal_insets = false;
        if width_mode == MeasureSpec::AT_MOST {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner()).phone_window_fields.clone()
                .upgrade().ok_or_else(|| unpaired("released original PhoneWindow fields"))?;
            let typed = {
                let fields = fields.lock().unwrap_or_else(|e| e.into_inner());
                if portrait { fields.fixed_width_minor.clone() } else { fields.fixed_width_major.clone() }
            };
            if let Some(typed) = typed {
                if typed.lock().unwrap_or_else(|e| e.into_inner()).data_type != 0 {
                    let width = typed_size(&typed, &metrics, || metrics.fields().width_pixels as f32)?;
                    let size = MeasureSpec::size(width_spec);
                    if width > 0 {
                        width_spec = MeasureSpec::make(width.min(size), MeasureSpec::EXACTLY);
                        fixed_width = true;
                    } else {
                        let insets = self.fields.lock().unwrap_or_else(|e| e.into_inner()).floating_insets;
                        width_spec = MeasureSpec::make(size.wrapping_sub(insets[0]).wrapping_sub(insets[2]), MeasureSpec::AT_MOST);
                        self.fields.lock().unwrap_or_else(|e| e.into_inner()).apply_floating_horizontal_insets = true;
                    }
                }
            }
        }
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).apply_floating_vertical_insets = false;
        if height_mode == MeasureSpec::AT_MOST {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner()).phone_window_fields.clone()
                .upgrade().ok_or_else(|| unpaired("released original PhoneWindow fields"))?;
            let typed = {
                let fields = fields.lock().unwrap_or_else(|e| e.into_inner());
                if portrait { fields.fixed_height_major.clone() } else { fields.fixed_height_minor.clone() }
            };
            if let Some(typed) = typed {
                if typed.lock().unwrap_or_else(|e| e.into_inner()).data_type != 0 {
                    let height = typed_size(&typed, &metrics, || metrics.fields().height_pixels as f32)?;
                    let size = MeasureSpec::size(height_spec);
                    if height > 0 {
                        height_spec = MeasureSpec::make(height.min(size), MeasureSpec::EXACTLY);
                    } else {
                        let window = self.fields.lock().unwrap_or_else(|e| e.into_inner()).window.clone()
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                            .upgrade().ok_or_else(|| unpaired("released original PhoneWindow"))?;
                        if window.attributes().flags.load(Ordering::Relaxed) & 0x100 == 0 {
                            let insets = self.fields.lock().unwrap_or_else(|e| e.into_inner()).floating_insets;
                            height_spec = MeasureSpec::make(size.wrapping_sub(insets[1]).wrapping_sub(insets[3]), MeasureSpec::AT_MOST);
                            self.fields.lock().unwrap_or_else(|e| e.into_inner()).apply_floating_vertical_insets = true;
                        }
                    }
                }
            }
        }
        self.frame.on_measure_super_in_read(self, width_spec, height_spec, source)?;
        let width = self.view().measured_width();
        width_spec = MeasureSpec::make(width, MeasureSpec::EXACTLY);
        let mut remeasure = false;
        if !fixed_width && width_mode == MeasureSpec::AT_MOST {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner()).phone_window_fields.clone()
                .upgrade().ok_or_else(|| unpaired("released original PhoneWindow fields"))?;
            let typed = {
                let fields = fields.lock().unwrap_or_else(|e| e.into_inner());
                if portrait { fields.min_width_minor.clone() } else { fields.min_width_major.clone() }
            };
            let screen_width = crate::native_system_resources::reference_configuration(resources.borrowed_handle())
                .map_err(resource_failure)?.screen_width_dp;
            let available = crate::native_typed_value_owner::apply_dimension(1,screen_width as f32,&metrics);
            if typed.lock().unwrap_or_else(|e| e.into_inner()).data_type != 0 {
                let minimum = typed_size(&typed, &metrics, || available)?;
                if width < minimum {
                    width_spec = MeasureSpec::make(minimum, MeasureSpec::EXACTLY);
                    remeasure = true;
                }
            }
        }
        if remeasure { self.frame.on_measure_super_in_read(self, width_spec, height_spec, source)?; }
        Ok(())
    }
}
