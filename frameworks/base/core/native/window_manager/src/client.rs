// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless access to the one WindowManagerGlobal; no client-local cache or service authority.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_window_manager_global::abi;
pub use abi::{LocalWindowManager, ScaleResult, BlastResult, PossibleDisplayInfos, DESCRIPTOR};
use native_handler_runtime::CallbackFailure;
#[derive(Debug)]
pub enum Error { Binder(binder::Status), Animation(CallbackFailure) }
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Binder(error) => write!(f, "{error}"), Self::Animation(error) => write!(f, "{error}") }
    }
}
impl std::error::Error for Error {}
pub use crate::native_window_manager_service_sdk::{StartingWindowRemovalInfo, WindowManagerGlobal};
pub use crate::native_window_manager_global::has_window_extensions_enabled;
/// Original IWindowManager.Stub.asInterface for a supplied Binder. Unlike
/// WindowManagerGlobal.getWindowManagerService this performs no cache selection,
/// animator initialization or extra service query.
pub struct WindowManagerInterface {
    binder: binder::SpIBinder,
    local: Option<native_framework_binder_client::LocalInterface>,
}
impl WindowManagerInterface {
    pub fn from_binder(binder: Option<binder::SpIBinder>) -> Option<Self> {
        binder.map(|binder| Self {
            local: native_framework_binder_client::LocalInterface::query(&binder, DESCRIPTOR),
            binder,
        })
    }

    /// Same original Stub.asInterface target, without WindowManagerGlobal cache selection.
    pub fn is_safe_mode_enabled(&self) -> Result<bool, CallbackFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalWindowManager>().is_safe_mode_enabled)(
                local.context()) };
        }
        let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &descriptor, 75, 0, true, |_| Ok(()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let reply = reply.parcel.expect("synchronous IWindowManager.isSafeModeEnabled reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()) != 0)
    }

    pub fn refresh_screen_capture_disabled(&self) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalWindowManager>().refresh_screen_capture_disabled)(
                local.context()) };
        }
        let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &descriptor, 48, 0, true, |_| Ok(()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let reply = reply.parcel.expect("synchronous IWindowManager.refreshScreenCaptureDisabled reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}
/// Original android.view.WindowManager.fixScale: Java Math.max(Math.min(scale, 20), 0).
/// NaN propagates, either signed zero becomes +0, and infinities clamp to an endpoint.
pub fn fix_scale(scale: f32) -> f32 {
    if scale.is_nan() { scale }
    else if scale >= 20.0 { 20.0 }
    else if scale <= 0.0 { 0.0 }
    else { scale }
}
