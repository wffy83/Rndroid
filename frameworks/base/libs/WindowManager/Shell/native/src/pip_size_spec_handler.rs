// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/pip/phone/PipSizeSpecHandler.java
// Copyright (C) 2022 The Android Open Source Project

//! Original PipSizeSpecHandler constructor/source branch and resource state, no positive sizing algorithm.
use crate::{display_layout::context_resources, pip_display_layout_state::PipDisplayLayoutState};
use native_application_abi::SourceBinding;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};
pub(crate) mod resources {
    include!(concat!(env!("OUT_DIR"), "/pip_shell_resource_ids.rs"));
}
pub(crate) mod framework_resources {
    include!(concat!(env!("OUT_DIR"), "/pip_framework_resource_ids.rs"));
}
struct SourceFields {
    _default_percent: f32,
    _minimum_percent: f32,
    optimized_aspect: f32,
}
enum SizeSpecSource {
    Large(Mutex<SourceFields>),
    Default(Mutex<SourceFields>),
}
struct Fields {
    default_min: i32,
    _overridable_min: i32,
    _edge: [i32; 2],
    _min_aspect: f32,
    max_aspect: f32,
}
/// SAME size-spec source singleton and original resource values for subsequent reached consumers.
pub struct PipSizeSpecHandler {
    context: InwardApplicationContext,
    _display: Arc<PipDisplayLayoutState>,
    implementation: SizeSpecSource,
    fields: Mutex<Fields>,
    _override_min: Mutex<Option<native_size_sdk::Size>>,
    _source: SourceBinding,
}
impl PipSizeSpecHandler {
    /// Original large-screen property -> leanback feature (short circuit) -> selected source ctor -> reload.
    pub fn new(
        context: InwardApplicationContext,
        display: Arc<PipDisplayLayoutState>,
        source: SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let application = context.rooted()?;
        let sdk = Context::from_borrowed(application.as_abi());
        let large = native_system_properties_read_sdk::get_boolean(
            "persist.wm.debug.enable_pip_size_large_screen",
            true,
        )? && !sdk
            .package_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .has_system_feature(Some("android.software.leanback"), 0)
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let implementation = if large {
            // Original two assignments parse separately, not one cached property or a swallowed failure.
            let default_percent =
                property_float("com.android.wm.shell.pip.phone.def_percentage", "0.6")?;
            let minimum_percent =
                property_float("com.android.wm.shell.pip.phone.min_percentage", "0.5")?;
            SizeSpecSource::Large(Mutex::new(SourceFields {
                _default_percent: default_percent,
                _minimum_percent: minimum_percent,
                optimized_aspect: 0.0,
            }))
        } else {
            SizeSpecSource::Default(Mutex::new(SourceFields {
                _default_percent: 0.0,
                _minimum_percent: 0.0,
                optimized_aspect: 0.0,
            }))
        };
        let owner = Arc::new(Self {
            context,
            _display: display,
            implementation,
            fields: Mutex::new(Fields {
                default_min: 0,
                _overridable_min: 0,
                _edge: [0; 2],
                _min_aspect: 0.0,
                max_aspect: 0.0,
            }),
            _override_min: Mutex::new(None),
            _source: source,
        });
        owner.reload_resources()?;
        Ok(owner)
    }
    /// Original reload keeps separate original commits when a later read fails.
    pub fn reload_resources(&self) -> Result<(), CallbackFailure> {
        let application = self.context.rooted()?;
        let sdk = Context::from_borrowed(application.as_abi());
        let res = context_resources(&sdk)?;
        let default_min = res
            .dimension(resources::DEFAULT_MINIMAL_SIZE_PIP_RESIZABLE_TASK)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
        lock(&self.fields).default_min = default_min;
        let overridable_min = res
            .dimension(resources::OVERRIDABLE_MINIMAL_SIZE_PIP_RESIZABLE_TASK)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
        lock(&self.fields)._overridable_min = overridable_min;
        let text = res
            .string(resources::CONFIG_DEFAULTPICTUREINPICTURESCREENEDGEINSETS)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
        let edge = if text.is_empty() {
            [0; 2]
        } else {
            let size =
                native_size_sdk::Size::parse(Some(&text.encode_utf16().collect::<Vec<_>>()))?;
            // Original two getDisplayMetrics evaluations and typed DIP multiplication/truncation.
            let width = (size.width() as f32 * res.display_metrics()?.density()) as i32;
            let height = (size.height() as f32 * res.display_metrics()?.density()) as i32;
            [width, height]
        };
        lock(&self.fields)._edge = edge;
        // The source reload performs its OWN original context.getResources call.
        let res = context_resources(&sdk)?;
        match &self.implementation {
            SizeSpecSource::Large(fields) => {
                let aspect = res
                    .float(resources::CONFIG_PIPLARGESCREENOPTIMIZEDASPECTRATIO)
                    .map_err(
                        native_resources_read_abi::ResourceReadError::into_callback_failure,
                    )?;
                lock(fields).optimized_aspect = aspect;
                let mut fields = lock(fields);
                if fields.optimized_aspect > 1.0 {
                    fields.optimized_aspect = 9.0 / 16.0;
                }
            }
            SizeSpecSource::Default(fields) => {
                let max_aspect = res
                    .float(resources::CONFIG_PICTUREINPICTUREASPECTRATIOLIMITFORMINSIZE)
                    .map_err(
                        native_resources_read_abi::ResourceReadError::into_callback_failure,
                    )?;
                lock(&self.fields).max_aspect = max_aspect;
                {
                    let mut fields = lock(&self.fields);
                    fields._min_aspect = 1.0 / fields.max_aspect;
                }
                let default_percent = res
                    .float(resources::CONFIG_PICTUREINPICTUREDEFAULTSIZEPERCENT)
                    .map_err(
                        native_resources_read_abi::ResourceReadError::into_callback_failure,
                    )?;
                lock(fields)._default_percent = default_percent;
                let minimum_percent = res
                    .fraction(resources::CONFIG_PIPSHORTESTEDGEPERCENT, 1, 1)
                    .map_err(
                        native_resources_read_abi::ResourceReadError::into_callback_failure,
                    )?;
                lock(fields)._minimum_percent = minimum_percent;
            }
        }
        Ok(())
    }
    /// Original default minimum field after the selected resource/source construction.
    pub fn default_min_size(&self) -> i32 {
        lock(&self.fields).default_min
    }
}
fn property_float(key: &str, fallback: &str) -> Result<f32, CallbackFailure> {
    let value = native_system_properties_read_sdk::get(key)?;
    native_float_parse_client::parse_float(Some(
        &if value.is_empty() { fallback } else { &value }
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
fn lock<T>(fields: &Mutex<T>) -> MutexGuard<'_, T> {
    fields
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
