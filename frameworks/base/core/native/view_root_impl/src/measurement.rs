// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Root's original measure calls and deferred exact-window sizing.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
use super::*;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use crate::native_view::MeasureSpec;

impl ViewRootImpl {
    pub(super) unsafe fn measure_hierarchy(&self, host: &crate::native_view::ViewReference,
        lp: &WindowAttributes, resources: &native_system_resources_client::Resources,
        desired_width: i32, desired_height: i32, for_root_size_only: bool)
        -> Result<bool, CallbackFailure> {
        let mut good_measure = false;
        if lp.width.load(Ordering::Relaxed) == -2 {
            // Original getter order and SAME mutable metrics object: getValue
            // may resolve references/configuration before getDimension reads it.
            let metrics = crate::native_system_resources::display_metrics_for_resources(&resources)
                .map_err(resource_failure)?;
            crate::native_system_resources::reference_get_value(resources.borrowed_handle(),
                native_system_resources_client::styleables::CONFIG_PREFDIALOGWIDTH,
                true, &self.tmp_value)?;
            let mut base_size = {
                let value = self.tmp_value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if value.data_type == 5 {
                    crate::native_typed_value_owner::apply_dimension(value.data as u32 & 0xf,
                        native_framework_resources::typed_value::complex_to_float(value.data as u32),&metrics) as i32
                } else { 0 }
            };
            if base_size != 0 && desired_width > base_size {
                let mut width_spec = Self::root_measure_spec(base_size, lp.width.load(Ordering::Relaxed),
                    lp.private_flags.load(Ordering::Relaxed));
                let height_spec = Self::root_measure_spec(desired_height, lp.height.load(Ordering::Relaxed),
                    lp.private_flags.load(Ordering::Relaxed));
                self.perform_measure(width_spec, height_spec)?;
                if host.view().measured_width_and_state() & 0x0100_0000 == 0 {
                    good_measure = true;
                } else {
                    // Java int addition wraps before truncating division.
                    base_size = base_size.wrapping_add(desired_width) / 2;
                    width_spec = Self::root_measure_spec(base_size, lp.width.load(Ordering::Relaxed),
                        lp.private_flags.load(Ordering::Relaxed));
                    self.perform_measure(width_spec, height_spec)?;
                    if host.view().measured_width_and_state() & 0x0100_0000 == 0 {
                        good_measure = true;
                    }
                }
            }
        }
        if !good_measure {
            let width_spec = Self::root_measure_spec(desired_width, lp.width.load(Ordering::Relaxed),
                lp.private_flags.load(Ordering::Relaxed));
            let height_spec = Self::root_measure_spec(desired_height, lp.height.load(Ordering::Relaxed),
                lp.private_flags.load(Ordering::Relaxed));
            if !for_root_size_only || !self.set_measured_root_size_from_spec(width_spec, height_spec) {
                self.perform_measure(width_spec, height_spec)?;
            } else {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_measure_deferred = true;
            }
            // Original captured host and short-circuit; goodMeasure never
            // performs this fallback-only windowSizeMayChange comparison.
            let root_width = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).width;
            if root_width != host.view().measured_width() { return Ok(true); }
            let root_height = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).height;
            if root_height != host.view().measured_height() { return Ok(true); }
        }
        Ok(false)
    }
    pub(super) unsafe fn perform_measure(&self, width_spec: i32, height_spec: i32)
        -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).view.is_none() { return Ok(()); }
        native_trace_client::trace_begin(1 << 3, Some("measure"));
        let measured = self.live_view().and_then(|view| view.measure(width_spec, height_spec));
        native_trace_client::trace_end(1 << 3);
        measured?;
        // A measure override may replace mView. Keep the original later live
        // reads, and never hold this Root's storage guard across that override.
        let width = self.live_view()?.view().measured_width();
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).measured_width = width;
        let height = self.live_view()?.view().measured_height();
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).measured_height = height;
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).view_measure_deferred = false;
        Ok(())
    }

    pub(super) fn set_measured_root_size_from_spec(&self, width_spec: i32, height_spec: i32) -> bool {
        if MeasureSpec::mode(width_spec) != MeasureSpec::EXACTLY
            || MeasureSpec::mode(height_spec) != MeasureSpec::EXACTLY { return false; }
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.measured_width = MeasureSpec::size(width_spec);
        fields.measured_height = MeasureSpec::size(height_spec);
        true
    }

    pub(super) fn root_measure_spec(window_size: i32, measurement: i32, private_flags: i32) -> i32 {
        let dimension = if private_flags & 0x1000 != 0 { -1 } else { measurement };
        match dimension {
            -1 => MeasureSpec::make(window_size, MeasureSpec::EXACTLY),
            -2 => MeasureSpec::make(window_size, MeasureSpec::AT_MOST),
            _ => MeasureSpec::make(dimension, MeasureSpec::EXACTLY),
        }
    }
}
