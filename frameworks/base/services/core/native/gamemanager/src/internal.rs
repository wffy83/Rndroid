// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original GameManagerInternal, within the same system_server artifact.

#[cfg(not(native_services_image))]
extern crate self as native_game_manager_internal;

use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_local_services::LocalService;
use std::ffi::c_void;

/// Original LocalServices key shared by SystemServer and ATMS.
pub const NAME: &str = "android.app.GameManagerInternal";

/// Same-platform provider contract. Arguments borrow the caller's complete
/// original nullable String. The registry reference retains the provider.
pub type ResolutionScalingFactor =
    unsafe fn(*mut c_void, Option<&[u16]>, i32) -> Result<f32, CallbackFailure>;

/// A retained reference to the single GameManagerService allocation.
pub struct GameManagerInternal(LocalService);

impl GameManagerInternal {
    /// Looks up the original nullable local service without initializing it.
    pub fn get() -> Option<Self> { LocalService::get(NAME).map(Self) }

    /// Reads the original selected game mode's resolution scale for this user.
    pub fn resolution_scaling_factor(
        &self, package: Option<&[u16]>, user_id: i32,
    ) -> Result<f32, CallbackFailure> {
        unsafe { (*self.0.table::<ResolutionScalingFactor>())(self.0.context(), package, user_id) }
    }
}
