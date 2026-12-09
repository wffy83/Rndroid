// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManager's narrow consumer for PackageInstaller committed-session broadcasts.
//!
//! D02 has already frozen the successful scrubbed `SessionInfo`, original session user, and
//! zero-to-two explicit package targets.  This adapter performs no Package, User, Role, or
//! Resources query: it only carries that immutable projection across AMS's existing main
//! Handler and BroadcastQueue path.

use binder::binder_impl::Parcel;
use crate::native_activity_manager_runtime::background_start::BackgroundStartPrivileges;
use crate::native_activity_manager_runtime::broadcast::{
    BroadcastOptions, BroadcastPayload, BroadcastQueueAuthority, BroadcastRequest, BroadcastResult,
};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use native_framework::native_intent::Intent;
use crate::native_package_installer::{
    PackageInstallerSessionCommitBroadcastConsumer, PackageSessionCommitBroadcastProjection,
};

const ACTION_SESSION_COMMITTED: &str = "android.content.pm.action.SESSION_COMMITTED";

/// AMS's retained D03 receipt for one D02 committed-session projection.
///
/// It deliberately retains only the existing main-Looper executor and BroadcastQueue authority.
/// All recipient, user, and `SessionInfo` facts remain inside the immutable D02 projection.
#[derive(Clone)]
pub struct ActivityManagerPackageSessionCommitBroadcastConsumer {
    handler: HandlerExecutor,
    broadcasts: BroadcastQueueAuthority,
}

impl ActivityManagerPackageSessionCommitBroadcastConsumer {
    /// Binds the consumer to AMS's already-created main Handler and BroadcastQueue.
    pub(crate) fn new(handler: &Handler, broadcasts: BroadcastQueueAuthority) -> Self {
        Self {
            handler: HandlerExecutor::new(handler),
            broadcasts,
        }
    }

    fn dispatch(&self, projection: &PackageSessionCommitBroadcastProjection) -> Result<(), String> {
        let payload = session_commit_payload(projection)?;
        for target in projection.targets() {
            // API 34's BroadcastHelper calls Intent.setPackage() for both recipients.  In
            // particular, the retained HOME component is proof of D02's choice, not a component
            // override: its package remains the explicit broadcast target.
            let request = BroadcastRequest {
                intent: Intent {
                    action: Some(ACTION_SESSION_COMMITTED.to_owned()),
                    package_name: Some(target.package_name().to_owned()),
                    ..Intent::default()
                },
                payload: payload.clone(),
                payload_filter: None,
                resolved_type: None,
                required_permissions: Vec::new(),
                excluded_permissions: Vec::new(),
                excluded_packages: Vec::new(),
                app_op: None,
                options: BroadcastOptions::default(),
                result_to: None,
                initial_result: BroadcastResult::default(),
                ordered: false,
                sticky: false,
                user_id: target.delivery_user_id(),
                timeout_exempt: false,
                share_identity: false,
                background_start_privileges: BackgroundStartPrivileges::None,
            };
            self.broadcasts
                .send_broadcast_from_system_server(request)
                .map_err(|error| {
                    format!(
                        "SESSION_COMMITTED enqueue for explicit package {} and user {} failed: {error}",
                        target.package_name(),
                        target.delivery_user_id()
                    )
                })?;
        }
        Ok(())
    }
}

impl PackageInstallerSessionCommitBroadcastConsumer
    for ActivityManagerPackageSessionCommitBroadcastConsumer
{
    fn ensure_ready(&self) -> Result<(), String> {
        // PackageInstaller checks its own PHASE_ACTIVITY_MANAGER_READY gate before producing a
        // committed-session event.  Its earlier systemReady preflight only needs to prove that
        // this already-constructed D03 receipt exists; requiring mProcessesReady here would
        // incorrectly turn that preflight into a later boot-phase dependency.
        Ok(())
    }

    fn accept_package_session_commit_broadcast(
        &self,
        projection: PackageSessionCommitBroadcastProjection,
    ) -> Result<(), String> {
        // AOSP sends neither broadcast if the frozen projection has no HOME or app-prediction
        // target.  Do not create a synthetic Handler or BroadcastQueue event for that case.
        if projection.targets().is_empty() {
            return Ok(());
        }

        let consumer = self.clone();
        // This direct PI -> AMS handoff arrives while PackageInstaller has cleared the original
        // Binder caller.  Keep that boundary through the main-Handler post; Handler dispatch
        // itself preserves the existing system_server main-Looper identity invariant.
        let _identity = BinderCallingIdentity::clear();
        self.handler
            .execute(move || {
                if let Err(error) = consumer.dispatch(&projection) {
                    // BroadcastQueue retains the record, receiver resolution, cold-start,
                    // retry, and process-generation semantics after a successful enqueue.  An
                    // enqueue rejection remains the one-way post-commit diagnostic boundary.
                    log::error!(
                        "ActivityManager: PackageInstaller SESSION_COMMITTED broadcast failed: {error}"
                    );
                }
            })
            .map_err(|error| {
                format!(
                    "ActivityManager main Handler rejected PackageInstaller SESSION_COMMITTED broadcast: {error}"
                )
            })
    }
}

/// Encodes the action-owned extras without recreating a generic Bundle.
///
/// The frozen PackageInstaller `NativeInstallSessionInfo` is already its owner-specific typed
/// Parcelable.  The following concrete user ID is the Native representation of
/// `Intent.EXTRA_USER`; it remains the original session user rather than the recipient's
/// profile-parent delivery user.
fn session_commit_payload(
    projection: &PackageSessionCommitBroadcastProjection,
) -> Result<BroadcastPayload, String> {
    let mut parcel = Parcel::new();
    parcel.write(projection.session_info()).map_err(|status| {
        format!("failed to parcel PackageInstaller SESSION_COMMITTED SessionInfo: {status:?}")
    })?;
    parcel
        .write(&projection.original_session_user_id())
        .map_err(|status| {
            format!("failed to parcel PackageInstaller SESSION_COMMITTED user: {status:?}")
        })?;
    parcel.marshal().map(BroadcastPayload).map_err(|status| {
        format!("failed to marshal PackageInstaller SESSION_COMMITTED extras: {status:?}")
    })
}
