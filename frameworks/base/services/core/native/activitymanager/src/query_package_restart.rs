// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AMS's receiver-side `ACTION_QUERY_PACKAGE_RESTART` check.
//!
//! `finishBooting` registers the receiver with Context. Its callback enters this same AMS
//! instance on the registering ActivityThread's Handler, once for each nullable package in the
//! ordered broadcast. This is the check-only `forceStopPackageLocked` call, including the
//! unconditional UriGrantsManagerInternal call reached when no service/provider matches.

#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::boot_finalization::ActivityManagerQueryRestartCheckEndpoint;
use crate::native_activity_manager_runtime::broadcast::BroadcastQueueAuthority;
use crate::native_activity_manager_runtime::content_provider::ActivityManagerContentProviderAuthority;
use crate::native_activity_manager_runtime::pending_intent::PendingIntentControllerAuthority;
use crate::native_activity_manager_runtime::process::ProcessListAuthority;
use crate::native_activity_manager_runtime::services::ActiveServicesAuthority;
#[cfg(native_services_image)]
use crate::native_activity_task_manager::ActivityTaskManagerLocalServiceLease as ActivityTaskManagerInternal;
#[cfg(not(native_services_image))]
use crate::native_activity_task_manager_internal_client::ActivityTaskManagerInternal;
use native_framework::native_handler_runtime::CallbackFailure;
use native_package_manager_internal_client::PackageManagerInternal;
use crate::native_uri_grants_internal_client::UriGrantsManagerInternal;
use std::fmt;
use std::sync::Arc;

const USER_SYSTEM: i32 = 0;
const PER_USER_RANGE: i32 = 100_000;
const MATCH_ANY_USER: i64 = 0x0040_0000;
// API-34 PackageManager.MATCH_DEBUG_TRIAGED_MISSING aliases MATCH_DIRECT_BOOT_AUTO.
const MATCH_DEBUG_TRIAGED_MISSING: i64 = 0x1000_0000;

#[derive(Debug)]
struct MissingOriginalOwner(&'static str);
impl fmt::Display for MissingOriginalOwner {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "AMS QUERY_PACKAGE_RESTART original owner {} is null",
            self.0
        )
    }
}
impl std::error::Error for MissingOriginalOwner {}

/// The one AMS instance's existing ProcessList, ActiveServices, BroadcastQueue, ProviderMap,
/// PendingIntentController and LocalServices.
/// The nullable ATMS/UGM references are the values captured at AMS construction; absence is
/// reported only if the receiver actually reaches that call, never as a boot registration gate.
pub struct ActivityManagerQueryPackageRestart {
    processes: ProcessListAuthority,
    services: ActiveServicesAuthority,
    broadcasts: BroadcastQueueAuthority,
    providers: ActivityManagerContentProviderAuthority,
    pending_intents: PendingIntentControllerAuthority,
    activity_task: Option<Arc<ActivityTaskManagerInternal>>,
    uri_grants: Option<Arc<UriGrantsManagerInternal>>,
}

impl ActivityManagerQueryPackageRestart {
    /// Retains references to the original owners; no package, process, activity or grant state
    /// is copied into the receiver.
    pub fn new(
        processes: ProcessListAuthority,
        services: ActiveServicesAuthority,
        broadcasts: BroadcastQueueAuthority,
        providers: ActivityManagerContentProviderAuthority,
        pending_intents: PendingIntentControllerAuthority,
        activity_task: Option<Arc<ActivityTaskManagerInternal>>,
        uri_grants: Option<Arc<UriGrantsManagerInternal>>,
    ) -> Self {
        Self {
            processes,
            services,
            broadcasts,
            providers,
            pending_intents,
            activity_task,
            uri_grants,
        }
    }

    fn query_locked(&self, package_name: Option<&str>) -> Result<bool, CallbackFailure> {
        // `getPackageManagerInternal()` lazily resolves the same LocalService. Java's
        // UserHandle.getAppId uses signed `%`, so an unknown package UID (-1) stays -1.
        let app_id = match package_name {
            Some(package_name) => {
                let package_manager = PackageManagerInternal::get().ok_or_else(|| {
                    CallbackFailure::new(MissingOriginalOwner("PackageManagerInternal"))
                })?;
                let utf16 = package_name.to_utf16_vec();
                package_manager
                    .package_uid(
                        &utf16,
                        MATCH_DEBUG_TRIAGED_MISSING | MATCH_ANY_USER,
                        USER_SYSTEM,
                    )
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
                    % PER_USER_RANGE
            }
            None => -1,
        };

        // The original nested mProcLock covers both ATMS and ProcessList calls. `|=` in Java
        // evaluates the second call even when ATMS already reported an activity.
        let mut did_something = self.processes.with_process_monitor(|| {
            let activity_task = self.activity_task.as_ref().ok_or_else(|| {
                CallbackFailure::new(MissingOriginalOwner("ActivityTaskManagerInternal"))
            })?;
            let activity =
                activity_task.on_force_stop_package(package_name, false, false, USER_SYSTEM)?;
            let process = self.processes.query_package_processes_for_force_stop(
                package_name,
                app_id,
                USER_SYSTEM,
                false,
            );
            Ok::<bool, CallbackFailure>(activity | process)
        })?;

        // ActiveServices' check-only result returns before ProviderMap and UriGrants.
        if self
            .services
            .bring_down_disabled_package_services(
                package_name,
                None,
                USER_SYSTEM,
                false,
                true,
                false,
            )
            .map_err(CallbackFailure::new)?
        {
            return Ok(true);
        }

        // The `packageName == null` branch is outside the `doit` guard in API-34 AMS.
        if package_name.is_none() {
            self.broadcasts
                .remove_sticky_broadcasts_for_user(USER_SYSTEM);
        }

        // ProviderMap's original check reads its canonical map on this callback thread.
        if self
            .providers
            .query_disabled_package_providers(package_name, None, USER_SYSTEM, false)
            .map_err(|error| error.into_callback_failure())?
        {
            return Ok(true);
        }

        // API-34 invokes UGM even when doit=false. For a null array element this can revoke
        // all non-persistable user-0 grants, so it cannot be omitted as a "query-only" shortcut.
        self.uri_grants
            .as_ref()
            .ok_or_else(|| CallbackFailure::new(MissingOriginalOwner("UriGrantsManagerInternal")))?
            .remove_uri_permissions_for_package(package_name, USER_SYSTEM, false, false)?;
        if package_name.is_none() {
            // appId=-1 is ignored by PendingIntentController when packageName is null.
            did_something |= self
                .pending_intents
                .remove_for_package(None, USER_SYSTEM, app_id as u32, false)
                .map_err(CallbackFailure::new)?;
        }
        Ok(did_something)
    }
}

impl ActivityManagerQueryRestartCheckEndpoint for ActivityManagerQueryPackageRestart {
    fn query_force_stop(&self, package_name: Option<&str>) -> Result<bool, CallbackFailure> {
        self.processes
            .with_activity_manager_monitor(|| self.query_locked(package_name))
    }
}
