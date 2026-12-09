// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production SystemServer composition and mandatory late attachment for LauncherApps.
//!
//! LauncherApps is constructed from real Package/User/Permission/Shortcut/Installer/D03 owner
//! adapters. D04 ActivityTask dispatch is the only deliberately late edge and rejects only the
//! operations which consume it until the real authority is attached.

#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_launcher_apps_owner::authority::{LauncherAppsAuthority, LauncherAppsAuthorityDependencies};
use crate::native_launcher_apps_owner::binder_service::{NativeLauncherAppsService, LAUNCHER_APPS_SERVICE_NAME};
use crate::native_launcher_apps_owner::model::{CallerIdentity, LauncherAction, LauncherAppsComponentDispatcher, LauncherAppsError};
use binder::Strong;
use native_launcher_apps_aidl::aidl::com::android::server::pm::nativelauncherapps::INativeLauncherApps::INativeLauncherApps;
use std::sync::Arc;

/// Complete unpublished LauncherApps owner retained by SystemServer from construction to
/// shutdown. This object never mirrors state from its source services.
pub struct NativeLauncherAppsSystemServer {
    authority: Arc<LauncherAppsAuthority>,
    binder: Strong<dyn INativeLauncherApps>,
}

impl NativeLauncherAppsSystemServer {
    /// Construct only after all real owner adapters exist.  The adapters are not optional so a
    /// missing D01/D02/D03 dependency cannot be hidden by a local substitute. The dependencies
    /// carry an explicit D04 dispatcher binding which may initially be unavailable.
    pub fn compose(dependencies: LauncherAppsAuthorityDependencies) -> Result<Self, LauncherAppsError> {
        let authority = LauncherAppsAuthority::new(dependencies);
        // Original constructor's two distinct Shortcut registrations. A completed first
        // registration is not undone when the second throws; its inner callback retains the
        // same outer authority through ShortcutService's real process-lifetime listener root.
        authority.attach_shortcut_event_sinks()?;
        authority.finish_constructor_context_lookup()?;
        let service = NativeLauncherAppsService::new(authority.clone());
        // One original mLauncherAppsImpl Binder identity, retained by SSM and publication.
        let binder = service.into_binder();
        Ok(Self { authority, binder })
    }

    /// Attaches the real D04 ActivityTaskManager/PendingIntent adapter exactly once. Publication
    /// does not depend on this edge; launch/token operations reject precisely until it is live.
    pub fn attach_d04_activity_task_dispatcher(
        &self,
        source: Arc<dyn LauncherAppsComponentDispatcher>,
    ) -> Result<(), LauncherAppsError> {
        self.authority.attach_activity_task_dispatcher(source)
    }

    /// Mirrors the post-publication part of `LauncherAppsService.onStart`: register Incremental
    /// package progress callbacks for enabled System profiles. AOSP publishes `launcherapps`
    /// before this registration. It intentionally uses the authority's shared `android.bg`
    /// listener, never a service-private
    /// executor.
    pub fn on_start(&self) -> Result<(), LauncherAppsError> {
        native_framework::native_framework_service_manager::add_service_original(
            &LAUNCHER_APPS_SERVICE_NAME.to_utf16_vec(), &self.binder.as_binder())
            .map_err(LauncherAppsError::Original)?;
        self.authority.register_loading_progress_for_incremental_apps()?;
        // Same-platform LocalServices owns this exact outer allocation. Its original inner
        // LocalService does not create another LauncherApps authority or a second registry.
        let result = unsafe { native_framework::native_local_services::add_service_owned(
            "com.android.server.pm.LauncherAppsService$LauncherAppsServiceInternal",
            self.authority.clone(), (&INTERNAL as *const LauncherAppsInternalTable).cast()) };
        if result != 0 {
            return Err(LauncherAppsError::Original(native_framework::native_throwable_sdk::illegal_state_message(
                Some(&"Overriding service registration".to_utf16_vec()))));
        }
        Ok(())
    }

    pub fn service_name(&self) -> &'static str {
        LAUNCHER_APPS_SERVICE_NAME
    }

    pub fn authority(&self) -> Arc<LauncherAppsAuthority> {
        self.authority.clone()
    }

}

/// Original internal startShortcut forwarding; ordinary Rust table within this platform build,
/// not a C API or a second transport. Only this owner interprets its own opaque context.
pub struct LauncherAppsInternalTable {
    pub start_shortcut: unsafe fn(*const std::ffi::c_void, &CallerIdentity, &LauncherAction)
        -> Result<bool, LauncherAppsError>,
}
unsafe fn start_shortcut(context: *const std::ffi::c_void, caller: &CallerIdentity,
    action: &LauncherAction) -> Result<bool, LauncherAppsError> {
    (*context.cast::<LauncherAppsAuthority>()).start_shortcut(caller, action)
}
static INTERNAL: LauncherAppsInternalTable = LauncherAppsInternalTable { start_shortcut };
// No Drop shutdown: an original constructor/onStart failure does not unregister an already
// published Binder, LocalService or constructor callback. Their process roots retain the owner.
