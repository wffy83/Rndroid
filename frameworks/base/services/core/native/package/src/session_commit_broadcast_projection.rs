// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package's immutable API-34 committed-session broadcast projection.
//!
//! PackageInstaller owns the successful session and its scrubbed `SessionInfo`; User owns the
//! nullable profile parent and Direct-Boot state; Role owns the current HOME holder; Package
//! owns the generation-bound HOME component and Resources-backed app-prediction package; D03
//! owns delivery. This adapter joins only those live facts on PI's existing cleared-identity
//! Handler path and exports no mutable topology to D03.

use crate::native_package_installer::{
    PackageInstallerActivityManagerEffectsSource, PackageInstallerSessionCommitBroadcastConsumer,
    PackageInstallerUserEnvironmentSource, PackageSessionCommitBroadcastProjection,
    PackageSessionCommitEvent,
};
use crate::native_package_service::PackageInstallerSnapshotFactsSource;
use crate::native_role_service::NativeDefaultHomeRoleProjection;
use crate::native_user_service::UserUnlockStateSource;
use std::sync::Arc;

/// Package-side adapter between PI's successful-session event and D03's frozen broadcast input.
///
/// It retains only live owner endpoints. In particular, it has no HOME/app-prediction cache, no
/// User topology copy, no session registry, no Handler, and no broadcast implementation.
pub struct NativePackageInstallerSessionCommitBroadcastProjectionAdapter {
    package: PackageInstallerSnapshotFactsSource,
    user: Arc<dyn PackageInstallerUserEnvironmentSource>,
    user_unlock_state: Arc<dyn UserUnlockStateSource>,
    default_home_role: NativeDefaultHomeRoleProjection,
    consumer: Arc<dyn PackageInstallerSessionCommitBroadcastConsumer>,
}

impl NativePackageInstallerSessionCommitBroadcastProjectionAdapter {
    /// Binds the exact live Package source shared with PI to frozen User/Role projections and
    /// D03's narrow receipt endpoint.
    pub fn new(
        package: PackageInstallerSnapshotFactsSource,
        user: Arc<dyn PackageInstallerUserEnvironmentSource>,
        user_unlock_state: Arc<dyn UserUnlockStateSource>,
        default_home_role: NativeDefaultHomeRoleProjection,
        consumer: Arc<dyn PackageInstallerSessionCommitBroadcastConsumer>,
    ) -> Self {
        Self {
            package,
            user,
            user_unlock_state,
            default_home_role,
            consumer,
        }
    }

    fn project(
        &self,
        event: PackageSessionCommitEvent,
    ) -> Result<PackageSessionCommitBroadcastProjection, String> {
        // PI checks this predicate together with its live PHASE_ACTIVITY_MANAGER_READY bit before
        // it posts owner work. Recheck the immutable half here so a wrongly wired caller cannot
        // make Package synthesize an update, staged, or failed-session broadcast.
        if !event.is_successful_new_install() {
            return Err(
                "Package received an ineligible PackageInstaller committed-session event"
                    .to_owned(),
            );
        }

        let original_session_user_id = event.original_session_user_id();
        // This intentionally follows `UserManagerService.getProfileParent(userId)` first, then
        // applies PMS's nullable fallback. User validates the concrete session user and retains
        // its activity-manager-ready lifecycle gate; Package never guesses profile topology.
        let delivery_user_id = self
            .user
            .profile_parent_for_session_commit(original_session_user_id)?
            .unwrap_or(original_session_user_id);
        if delivery_user_id < 0 {
            return Err(
                "User returned an invalid profile parent for PackageInstaller session commit"
                    .to_owned(),
            );
        }
        // `ComputerEngine.getHomeActivitiesAsUser()` makes an implicit Direct-Boot choice via
        // UserManagerInternal. Read that live User fact before acquiring the Package receipt;
        // Package's persisted per-user package state is not an unlock-state substitute.
        let delivery_user_is_unlocking_or_unlocked = self
            .user_unlock_state
            .is_user_unlocking_or_unlocked(u32::try_from(delivery_user_id).map_err(|_| {
                "PackageInstaller session-commit delivery user exceeds User range".to_owned()
            })?)?;

        // This is a receipt, not a held Package lock. Calls into Role below therefore cannot
        // invert Package/Role locking; each Package query rejects if its original generation has
        // changed, and we revalidate immediately before handing immutable data to D03.
        let package = self.package.fresh_snapshot()?;
        let default_home_component = match self
            .default_home_role
            .default_home_package_after_identity_clear(delivery_user_id)?
        {
            Some(role_home_package) => package.session_commit_default_home_component(
                delivery_user_id,
                &role_home_package,
                delivery_user_is_unlocking_or_unlocked,
            )?,
            // No Role holder is an authoritative no-launcher result. Do not fall back to stale
            // preferred activities, resolver priority, or Package visibility state.
            None => None,
        };
        let app_prediction_service_package =
            package.session_commit_app_prediction_service_package()?;

        if !self.package.is_generation_current(package.generation())? {
            return Err(format!(
                "Package generation {} became stale during committed-session broadcast projection",
                package.generation()
            ));
        }

        event.into_broadcast_projection(
            delivery_user_id,
            default_home_component,
            app_prediction_service_package,
        )
    }
}

impl PackageInstallerActivityManagerEffectsSource
    for NativePackageInstallerSessionCommitBroadcastProjectionAdapter
{
    fn ensure_ready(&self) -> Result<(), String> {
        // Role's publication is deliberately not queried here: PI's normal systemReady sequence
        // occurs before the successful-session `PHASE_ACTIVITY_MANAGER_READY` gate. The actual
        // role read below is live and fails closed if that later publication is absent.
        self.package.ensure_ready()?;
        self.user.ensure_ready()?;
        self.consumer.ensure_ready()
    }

    fn handoff_package_session_committed(
        &self,
        event: PackageSessionCommitEvent,
    ) -> Result<(), String> {
        // `NativePackageInstallerService::submit` already has BinderCallingIdentity::clear()
        // alive before it reaches this adapter. Do not introduce a second identity transition or
        // defer work: API 34's User/Role/Package reads belong to that same PI owner dispatch.
        let projection = self.project(event)?;
        self.consumer
            .accept_package_session_commit_broadcast(projection)
    }
}
