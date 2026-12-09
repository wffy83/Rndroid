// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Utilities.pxToSp: Resources.mSystem, not the incoming View resources.
use native_handler_runtime::CallbackFailure;
impl super::Utilities {
    pub fn px_to_sp(size: f32) -> Result<f32, CallbackFailure> {
        Ok(size
            / native_system_resources_client::Resources::system()
                .display_metrics()?
                .scaled_density())
    }
}
