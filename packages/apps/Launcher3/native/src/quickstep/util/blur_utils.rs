// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Quickstep BlurUtils's ordered short-circuit capability decision.
use native_handler_runtime::CallbackFailure;
pub fn supports_blurs_on_windows()->Result<bool,CallbackFailure>{
    if !native_cross_window_blur_listeners_client::cross_window_blur_supported(){return Ok(false);}
    if !native_activity_manager_graphics_sdk::is_high_end_gfx()?{return Ok(false);}
    Ok(!native_system_properties_read_sdk::get_boolean("persist.sysui.disableBlur",false)?)
}
