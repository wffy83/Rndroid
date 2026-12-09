// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/pip/PipBoundsAlgorithm.java
// Copyright (C) 2020 The Android Open Source Project

//! Original PipBoundsAlgorithm ctor/reload, leaving positive PiP sizing algorithms unissued.
use crate::{
    display_layout::context_resources,
    phone_pip_keep_clear_algorithm::PhonePipKeepClearAlgorithm,
    pip_bounds_state::PipBoundsState,
    pip_size_spec_handler::{framework_resources, resources, PipSizeSpecHandler},
    pip_snap_algorithm::PipSnapAlgorithm,
};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};
struct Fields {
    default_aspect: f32,
    _min_aspect: f32,
    _max_aspect: f32,
    _gravity: i32,
}
/// Original same cached bounds/snap/keep-clear/size-spec inputs; no algorithm copies.
pub struct PipBoundsAlgorithm {
    bounds: Arc<PipBoundsState>,
    _snap: Arc<PipSnapAlgorithm>,
    _keep_clear: Arc<PhonePipKeepClearAlgorithm>,
    _size_spec: Arc<PipSizeSpecHandler>,
    fields: Mutex<Fields>,
}
impl PipBoundsAlgorithm {
    /// Original reload -> only after success sets SAME bounds state's initial aspect ratio.
    pub fn new(
        context: InwardApplicationContext,
        bounds: Arc<PipBoundsState>,
        snap: Arc<PipSnapAlgorithm>,
        keep_clear: Arc<PhonePipKeepClearAlgorithm>,
        size_spec: Arc<PipSizeSpecHandler>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self {
            bounds,
            _snap: snap,
            _keep_clear: keep_clear,
            _size_spec: size_spec,
            fields: Mutex::new(Fields {
                default_aspect: 0.0,
                _min_aspect: 0.0,
                _max_aspect: 0.0,
                _gravity: 0,
            }),
        });
        owner.reload_resources(&context)?;
        owner
            .bounds
            .set_aspect_ratio(lock(&owner.fields).default_aspect);
        Ok(owner)
    }
    /// Original partial commits in resource order; reload does NOT reset the bounds-state ratio.
    pub fn reload_resources(
        &self,
        context: &InwardApplicationContext,
    ) -> Result<(), CallbackFailure> {
        let application = context.rooted()?;
        let sdk = Context::from_borrowed(application.as_abi());
        let res = context_resources(&sdk)?;
        let default_aspect = res
            .float(resources::CONFIG_PICTUREINPICTUREDEFAULTASPECTRATIO)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
        lock(&self.fields).default_aspect = default_aspect;
        let gravity = res
            .integer(resources::CONFIG_DEFAULTPICTUREINPICTUREGRAVITY)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
        lock(&self.fields)._gravity = gravity;
        // Original local parse is still evaluated even though this method does not store its result.
        let text = res
            .string(resources::CONFIG_DEFAULTPICTUREINPICTURESCREENEDGEINSETS)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
        if !text.is_empty() {
            let _size =
                native_size_sdk::Size::parse(Some(&text.encode_utf16().collect::<Vec<_>>()))?;
        }
        let min_aspect = res
            .float(framework_resources::CONFIG_PICTUREINPICTUREMINASPECTRATIO)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
        lock(&self.fields)._min_aspect = min_aspect;
        let max_aspect = res
            .float(framework_resources::CONFIG_PICTUREINPICTUREMAXASPECTRATIO)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
        lock(&self.fields)._max_aspect = max_aspect;
        Ok(())
    }
    /// Same original snap algorithm instance for actual constructor consumers.
    pub fn snap_algorithm(&self) -> Arc<PipSnapAlgorithm> {
        self._snap.clone()
    }
}
fn lock<T>(fields: &Mutex<T>) -> MutexGuard<'_, T> {
    fields
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
