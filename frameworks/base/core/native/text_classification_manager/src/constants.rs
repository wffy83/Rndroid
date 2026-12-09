// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TextClassificationConstants, whose selected getter always reads
//! DeviceConfig's actual process-shared source, not a manager-local flag cache.
use native_handler_runtime::CallbackFailure;
use once_cell::sync::Lazy;
use std::sync::Arc;
/// Original settings object; DeviceConfig remains the shared flag authority.
pub struct TextClassificationConstants;
static DEFAULT: Lazy<Arc<TextClassificationConstants>> = Lazy::new(TextClassificationConstants::new);
impl TextClassificationConstants {
    /// Creates an independent settings facade, without caching DeviceConfig values.
    pub fn new() -> Arc<Self> { Arc::new(Self) }
    /// Returns the original class's same default settings allocation.
    pub fn default_settings() -> Arc<Self> { DEFAULT.clone() }
    /// Performs the actual current DeviceConfig lookup with the original true default.
    pub fn smart_selection_animation_enabled(&self) -> Result<bool, CallbackFailure> {
        native_device_config_read::get_boolean("textclassifier", "smart_select_animation_enabled", true)
            .map_err(native_device_config_read::AppError::into_callback_failure)
    }
}
