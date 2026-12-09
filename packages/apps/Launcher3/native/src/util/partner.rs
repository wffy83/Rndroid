// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Partner discovery. Package resolves the receiver query under the
//! actual caller; each returned receiver's resources are then obtained in order.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ResourceReadError, Resources};

pub struct Partner { package: String, resources: Resources }
impl Partner {
    pub fn get(context: &Context) -> Result<Option<Self>, CallbackFailure> {
        let manager = context.package_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let intent = native_intent_sdk::Intent::new_action(Some(
            &"com.android.launcher3.action.PARTNER_CUSTOMIZATION".to_utf16_vec()))?;
        for package in manager.query_broadcast_receiver_package_names(&intent, 0x0010_0000)? {
            match manager.resources_for_application(&package) {
                Ok(resources) => return Ok(Some(Self { package, resources })),
                Err(native_context_sdk::Error::NameNotFound(_original)) => {
                    native_log_output::warning_nullable(native_log_output::MAIN,
                        Some(&"Launcher.Partner".to_utf16_vec()),
                        Some(&format!("Failed to find resources for {package}").to_utf16_vec()))?;
                },
                Err(original) => return Err(original.into_callback_failure()),
            }
        }
        Ok(None)
    }
    pub fn int_value(&self, name: &str, default: i32) -> Result<i32, CallbackFailure> {
        let id = self.resources.named_identifier(name, "integer", &self.package)
            .map_err(ResourceReadError::into_callback_failure)?;
        if id as i32 > 0 { self.resources.integer(id).map_err(ResourceReadError::into_callback_failure) }
        else { Ok(default) }
    }
    pub fn dimen_value(&self, name: &str, default: i32) -> Result<f32, CallbackFailure> {
        let id = self.resources.named_identifier(name, "dimen", &self.package)
            .map_err(ResourceReadError::into_callback_failure)?;
        if id as i32 > 0 { self.resources.dimension_float(id).map_err(ResourceReadError::into_callback_failure) }
        else { Ok(default as f32) }
    }

    pub fn xml_layout(&self, name: &str) -> Result<Option<(&Resources, u32)>, CallbackFailure> {
        let id = self.resources.named_identifier(name, "xml", &self.package)
            .map_err(ResourceReadError::into_callback_failure)?;
        Ok((id != 0).then_some((&self.resources, id)))
    }
}
