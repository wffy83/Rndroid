// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StatusBarManagerInternal registration and same-process references.
use super::service::StatusBarManagerService;
#[cfg(target_os = "android")]
use native_framework::{native_appearance_region, native_letterbox_details};
use native_appearance_region::AppearanceRegion;
use native_letterbox_details::LetterboxDetails;
use std::sync::{Arc, Mutex};

pub(in crate::native_statusbar) const NAME: &str = "com.android.server.statusbar.StatusBarManagerInternal";

/// Original Director observer's actual Binder callback, shared with Framework.
#[cfg(target_os = "android")]
pub use native_framework::native_biometric_interfaces::udfps_refresh_rate_callback::IUdfpsRefreshRateRequestCallback as UdfpsRefreshRateCallback;
#[cfg(not(target_os = "android"))]
pub use native_biometric_interfaces::udfps_refresh_rate_callback::IUdfpsRefreshRateRequestCallback as UdfpsRefreshRateCallback;

/// Original fixed-size nullable-element array retained through the WMS post,
/// service state and registration result.
pub type ReferenceArray<T> = Arc<Mutex<Box<[Option<Arc<T>>]>>>;

/// The original ordered onSystemBarAttributesChanged arguments, borrowed from the queued
/// DisplayPolicy callback. This carrier neither snapshots nor owns separate status-bar state.
pub struct SystemBarAttributesChanged<'a> {
    /// Original displayId.
    pub display_id: i32,
    /// Original appearance flags.
    pub appearance: i32,
    /// Original appearanceRegions array elements.
    pub appearance_regions: &'a ReferenceArray<AppearanceRegion>,
    /// Original navbarColorManagedByIme.
    pub navbar_color_managed_by_ime: bool,
    /// Original behavior flags.
    pub behavior: i32,
    /// Original requestedVisibleTypes.
    pub requested_visible_types: i32,
    /// Original nullable focused application package name.
    pub focused_app: Option<&'a [u16]>,
    /// Original letterboxDetails array elements.
    pub letterbox_details: &'a ReferenceArray<LetterboxDetails>,
}

/// Reference to the published status-bar service.
pub(crate) type StatusBarManagerInternal = Arc<StatusBarManagerService>;

/// Resolves the original nullable LocalServices entry.
pub(crate) fn get() -> Option<StatusBarManagerInternal> {
    native_framework::native_local_services::get_typed_service(NAME).map(|owner| {
        owner.downcast().expect("StatusBarManagerInternal provider type")
    })
}
