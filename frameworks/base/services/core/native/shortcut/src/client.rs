// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ShortcutManager's actual cached nullable Binder client. Android API bodies
//! use this same final service; server state/authority is not folded into Frame.
#![allow(missing_docs)]
#[cfg(not(target_os = "android"))]
#[path = "client_legacy.rs"]
mod legacy;
#[cfg(not(target_os = "android"))]
pub use legacy::*;
#[cfg(target_os = "android")]
use binder::{Status, Strong};
#[cfg(target_os = "android")]
use native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::INativeShortcut::INativeShortcut;
#[cfg(target_os = "android")]
pub const SHORTCUT_SERVICE_NAME: &str = "shortcut";
#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct NativeShortcutClient { service: Option<Strong<dyn INativeShortcut>> }
#[cfg(target_os = "android")]
impl NativeShortcutClient {
    pub fn new(service: Strong<dyn INativeShortcut>) -> Self { Self::from_nullable(Some(service)) }
    pub fn from_nullable(service: Option<Strong<dyn INativeShortcut>>) -> Self { Self { service } }
    pub fn connect() -> binder::Result<Self> {
        binder::get_interface::<dyn INativeShortcut>(SHORTCUT_SERVICE_NAME).map(Self::new).map_err(Status::from)
    }
    /// Same constructor field: no reconnect, owner lookup or state conversion.
    pub fn cached_service(&self) -> Option<&Strong<dyn INativeShortcut>> { self.service.as_ref() }
}
