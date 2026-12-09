// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AMS-owned projections required by Android 14 DomainVerification.
//!
//! DomainVerification owns command parsing, verifier selection, actions, extras and option
//! values. These zero-state adapters expose only UserController's fixed shell gate and
//! BroadcastQueue's explicit system-server delivery path.

use crate::native_activity_manager_runtime::broadcast::{
    BroadcastError, BroadcastOptions, BroadcastPayload, BroadcastQueueAuthority,
    BroadcastSendDisposition, ExplicitSystemBroadcastRequest,
};
use crate::native_activity_manager_runtime::user_controller::{
    ActivityManagerIncomingUserError, UserControllerAuthority,
};
use crate::native_domain_verification::{
    DomainVerificationActivityManagerEffects, DomainVerificationBroadcastEffects,
    VerificationBroadcast,
};
use native_framework::native_intent::ComponentName;
use std::sync::Arc;

/// Fixed ActivityManager projection used only by DomainVerification's API-34 shell commands.
#[derive(Clone)]
pub struct DomainVerificationShellIncomingUserProjection {
    users: Arc<UserControllerAuthority>,
}

impl DomainVerificationShellIncomingUserProjection {
    pub(crate) fn new(users: Arc<UserControllerAuthority>) -> Self {
        Self { users }
    }

    /// Resolves one shell user while preserving AMS's typed failure category.
    pub fn translate_shell_user_typed(
        &self,
        calling_uid: i32,
        calling_pid: i32,
        requested_user_id: i32,
        allow_all: bool,
        operation: &str,
    ) -> Result<i32, ActivityManagerIncomingUserError> {
        self.users.translate_domain_verification_shell_user(
            calling_uid,
            calling_pid,
            requested_user_id,
            allow_all,
            operation,
        )
    }
}

impl DomainVerificationActivityManagerEffects for DomainVerificationShellIncomingUserProjection {
    fn translate_shell_user(
        &self,
        calling_uid: i32,
        calling_pid: i32,
        requested_user_id: i32,
        allow_all: bool,
        operation: &str,
    ) -> Result<i32, String> {
        self.translate_shell_user_typed(
            calling_uid,
            calling_pid,
            requested_user_id,
            allow_all,
            operation,
        )
        .map_err(|error| error.to_string())
    }
}

/// Fixed AMS/BroadcastQueue projection for owner-composed verifier requests.
#[derive(Clone)]
pub struct DomainVerificationBroadcastProjection {
    broadcasts: BroadcastQueueAuthority,
}

impl DomainVerificationBroadcastProjection {
    pub(crate) fn new(broadcasts: BroadcastQueueAuthority) -> Self {
        Self { broadcasts }
    }

    /// Carries action/component/opaque extras/options into AMS and retains its typed result.
    pub fn send_verification_broadcast_typed(
        &self,
        request: VerificationBroadcast,
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        let options = BroadcastOptions::temporary_app_allowlist(
            request.options.temporary_allowlist_duration_millis,
            request.options.temporary_allowlist_type,
            request.options.temporary_allowlist_reason_code,
            Some(&request.options.temporary_allowlist_reason_tag),
        );
        self.broadcasts
            .send_explicit_broadcast_from_system_server(ExplicitSystemBroadcastRequest {
                action: request.action,
                component: ComponentName::new(
                    request.component.package_name(),
                    request.component.class_name(),
                ),
                owner_payload: BroadcastPayload(request.payload.bytes().to_vec()),
                user_id: request.user_id,
                receiver_flags: request.receiver_flags,
                options,
            })
    }
}

impl DomainVerificationBroadcastEffects for DomainVerificationBroadcastProjection {
    fn send_verification_broadcast(&self, request: VerificationBroadcast) -> Result<(), String> {
        self.send_verification_broadcast_typed(request)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}
