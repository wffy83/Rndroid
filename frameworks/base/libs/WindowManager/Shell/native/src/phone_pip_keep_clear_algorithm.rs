// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/pip/phone/PhonePipKeepClearAlgorithm.java
// Copyright (C) 2022 The Android Open Source Project

//! Original PhonePipKeepClearAlgorithm constructor property/resource state.
use crate::{display_layout::context_resources, pip_size_spec_handler::resources};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::{
    atomic::{AtomicI32, Ordering},
    Arc,
};
/// Actual selected keep-clear instance, not a constant disabled optional provider.
pub struct PhonePipKeepClearAlgorithm {
    _gravity_enabled: bool,
    padding: AtomicI32,
}
impl PhonePipKeepClearAlgorithm {
    /// Original property field initializer before the constructor's resource read.
    pub fn new(context: &InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let gravity = native_system_properties_read_sdk::get_boolean(
            "persist.wm.debug.enable_pip_keep_clear_algorithm_gravity",
            false,
        )?;
        let owner = Arc::new(Self {
            _gravity_enabled: gravity,
            padding: AtomicI32::new(0),
        });
        owner.reload_resources(context)?;
        Ok(owner)
    }
    /// Original same Resources getDimensionPixelSize, no context/display/padding copies.
    pub fn reload_resources(
        &self,
        context: &InwardApplicationContext,
    ) -> Result<(), CallbackFailure> {
        let application = context.rooted()?;
        let sdk = Context::from_borrowed(application.as_abi());
        let value = context_resources(&sdk)?
            .dimension(resources::PIP_KEEP_CLEAR_AREAS_PADDING)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
        self.padding.store(value, Ordering::Relaxed);
        Ok(())
    }
}
