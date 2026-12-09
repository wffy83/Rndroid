// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Constructor-end InputManagerInternal publication in the original registry.
use super::service_constructor::InputManagerService;
use native_framework::native_local_services::{add_typed_service, get_typed_service};
use native_framework::native_local_services::DuplicateService;
use std::sync::Arc;

const NAME: &str = "com.android.server.input.InputManagerInternal";

/// DMS-owned DisplayViewport value copied across the original InputManagerInternal boundary.
/// The Input owner converts it to the existing C++ DisplayViewport under NativeInputManager's
/// policy lock; no DMS collection or mutable viewport state is retained by this client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DisplayViewport {
    /// Logical display associated with this physical viewport.
    pub display_id: i32,
    /// Rotation in quarter turns.
    pub orientation: i32,
    /// Logical left, top, right and bottom edges.
    pub logical_frame: [i32; 4],
    /// Physical left, top, right and bottom edges.
    pub physical_frame: [i32; 4],
    /// Physical device width.
    pub device_width: i32,
    /// Physical device height.
    pub device_height: i32,
    /// Whether the display is active for input.
    pub is_active: bool,
    /// Original physical display unique identifier.
    pub unique_id: String,
    /// Optional physical display port.
    pub physical_port: Option<u8>,
    /// Internal, external or virtual viewport classification.
    pub viewport_type: i32,
}

pub(crate) type InputManagerInternal = Arc<InputManagerService>;

pub(crate) fn get_input_manager_internal() -> Option<InputManagerInternal> {
    get_typed_service(NAME).map(|owner| owner.downcast().expect("InputManagerInternal provider type"))
}

pub(super) fn publish_service(service: Arc<InputManagerService>) -> Result<(), String> {
    if add_typed_service(NAME, service) != 0 {
        return Err(DuplicateService.to_string());
    }
    Ok(())
}
