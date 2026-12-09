// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherAppWidgetProviderInfo: the Framework provider metadata
//! remains opaque; only Launcher's original span fields live in this subclass.
use crate::invariant_device_profile::InvariantDeviceProfile;
use native_application_client::InwardApplicationContext;
use native_component_name_sdk::ComponentName;
use native_context_sdk::{AppWidgetProviderInfo, PackageManager};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Default, Clone)]
pub struct Spans {
    pub span_x: i32,
    pub span_y: i32,
    pub min_span_x: i32,
    pub min_span_y: i32,
    pub max_span_x: i32,
    pub max_span_y: i32,
    min_size_fulfilled: bool,
}
pub struct LauncherAppWidgetProviderInfo {
    pub base: AppWidgetProviderInfo,
    spans: Mutex<Spans>,
}
impl LauncherAppWidgetProviderInfo {
    pub fn from_provider_info(context: &InwardApplicationContext, info: &AppWidgetProviderInfo)
        -> Result<Arc<Self>, CallbackFailure> {
        // Same writeToParcel / super(Parcel) copy, not a hand-selected public
        // field DTO. The shared owner retains its codec and nullable fields.
        let value = Arc::new(Self { base: info.parcel_copy()?, spans: Mutex::new(Spans::default()) });
        let idp = crate::image::class_fields()?.invariant_device_profile(context)?;
        value.init_spans(&idp)?;
        Ok(value)
    }
    /// The actual Launcher subclass branch reuses this same allocation.
    pub fn from_launcher_info(value: &Arc<Self>, idp: &InvariantDeviceProfile)
        -> Result<Arc<Self>, CallbackFailure> {
        value.init_spans(idp)?;
        Ok(value.clone())
    }
    pub fn spans(&self) -> Spans { lock(&self.spans).clone() }
    pub fn component(&self) -> Result<Option<ComponentName>, CallbackFailure> { self.base.provider() }
    pub fn user(&self) -> Result<i32, CallbackFailure> { self.base.profile() }
    /// Same getProfile result, preserved for WidgetItem's original UserHandle field.
    pub fn user_object(&self) -> Result<native_user_handle_sdk::UserHandle, CallbackFailure> {
        self.base.profile_object()
    }
    pub fn label(&self, manager: Option<&PackageManager>) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.base.load_label(manager)
    }
    pub fn widget_features(&self) -> Result<i32, CallbackFailure> { self.base.widget_features() }
    pub fn is_min_size_fulfilled(&self) -> bool { lock(&self.spans).min_size_fulfilled }
    pub fn init_spans(&self, idp: &InvariantDeviceProfile) -> Result<(), CallbackFailure> {
        let mut min_x = 0;
        let mut min_y = 0;
        let mut max_x = idp.fields().num_columns;
        let mut max_y = idp.fields().num_rows;
        let mut span_x = 0;
        let mut span_y = 0;
        for dp in idp.supported_profiles()? {
            let cell = dp.cell_size()?;
            let padding = dp.layout().widget_padding;
            min_x = min_x.max(span(padding[0].wrapping_add(padding[2]), self.base.min_resize_width()?,
                dp.layout().cell_layout_border_space_px[0], cell[0] as f32));
            min_y = min_y.max(span(padding[1].wrapping_add(padding[3]), self.base.min_resize_height()?,
                dp.layout().cell_layout_border_space_px[1], cell[1] as f32));
            if crate::utilities::Utilities::get()?.atleast_s {
                if self.base.max_resize_width()? > 0 {
                    max_x = max_x.min(span(padding[0].wrapping_add(padding[2]), self.base.max_resize_width()?,
                        dp.layout().cell_layout_border_space_px[0], cell[0] as f32));
                }
                if self.base.max_resize_height()? > 0 {
                    max_y = max_y.min(span(padding[1].wrapping_add(padding[3]), self.base.max_resize_height()?,
                        dp.layout().cell_layout_border_space_px[1], cell[1] as f32));
                }
            }
            span_x = span_x.max(span(padding[0].wrapping_add(padding[2]), self.base.min_width()?,
                dp.layout().cell_layout_border_space_px[0], cell[0] as f32));
            span_y = span_y.max(span(padding[1].wrapping_add(padding[3]), self.base.min_height()?,
                dp.layout().cell_layout_border_space_px[1], cell[1] as f32));
        }
        if crate::utilities::Utilities::get()?.atleast_s {
            max_x = max_x.max(min_x);
            max_y = max_y.max(min_y);
            if self.base.target_cell_width()? >= min_x && self.base.target_cell_width()? <= max_x
                && self.base.target_cell_height()? >= min_y && self.base.target_cell_height()? <= max_y {
                span_x = self.base.target_cell_width()?;
                span_y = self.base.target_cell_height()?;
            }
        }
        // Original ordered public-field assignment; no storage Mutex crosses
        // a Framework API, callback, or final external reference release.
        lock(&self.spans).min_span_x = span_x.min(min_x);
        lock(&self.spans).min_span_y = span_y.min(min_y);
        lock(&self.spans).max_span_x = max_x;
        lock(&self.spans).max_span_y = max_y;
        lock(&self.spans).min_size_fulfilled = span_x.min(min_x) <= idp.fields().num_columns
            && span_y.min(min_y) <= idp.fields().num_rows;
        lock(&self.spans).span_x = span_x.min(idp.fields().num_columns);
        lock(&self.spans).span_y = span_y.min(idp.fields().num_rows);
        Ok(())
    }
}
fn span(padding: i32, size: i32, spacing: i32, cell_size: f32) -> i32 {
    let value = (size.wrapping_add(padding).wrapping_add(spacing) as f32)
        / (cell_size + spacing as f32);
    // Original float division is widened only at the Math.ceil(double) call.
    1.max(native_java_math_sdk::ceil(value as f64) as i32)
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
