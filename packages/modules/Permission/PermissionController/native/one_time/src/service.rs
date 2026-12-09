// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! User-scoped Native PermissionController authority for one-time timeout delivery.
//!
//! The system-server producer remains the owner of the shared `android.perm` Handler and of the
//! one-time session lifecycle. This module owns only the PermissionController callback endpoint:
//! it authorizes the incoming Binder caller, creates Android's per-callback stats session ID, and
//! synchronously runs the existing timeout executor on the receiving Binder thread.

use super::{ExecutionError, OneTimeTimeoutExecutor, OneTimeTimeoutPlan};
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::sync::Arc;

/// `Constants.INVALID_SESSION_ID`.
pub const INVALID_SESSION_ID: i64 = 0;

/// Source of the one random stats session ID created for an expired one-time session.
pub trait OneTimeSessionIdSource: Send + Sync + 'static {
    /// Returns a value other than [`INVALID_SESSION_ID`].
    fn next_session_id(&self) -> Result<i64, String>;
}

/// Android production source corresponding to `Utils.getValidSessionId()`.
///
/// A file descriptor is opened only for the read and is released before the callback continues;
/// this owner retains neither a random generator nor a worker thread.
pub struct SystemOneTimeSessionIdSource;

impl OneTimeSessionIdSource for SystemOneTimeSessionIdSource {
    fn next_session_id(&self) -> Result<i64, String> {
        loop {
            let mut bytes = [0_u8; std::mem::size_of::<i64>()];
            let mut random = File::open("/dev/urandom")
                .map_err(|error| format!("cannot open /dev/urandom: {error}"))?;
            random
                .read_exact(&mut bytes)
                .map_err(|error| format!("cannot read /dev/urandom: {error}"))?;
            let session_id = i64::from_ne_bytes(bytes);
            if session_id != INVALID_SESSION_ID {
                return Ok(session_id);
            }
        }
    }
}

/// Narrow DeviceConfig read required before restarting a one-time session.
///
/// The concrete Android adapter clears the Binder calling identity around this read, matching
/// `AppPermissionGroup.persistChanges`; absence or failure is propagated to the timeout caller.
pub trait OneTimeSessionConfigReader: Send + Sync + 'static {
    /// Reads the current permissions-namespace timeout and killed-delay values.
    fn read_session_parameters(&self) -> Result<super::OneTimeSessionParameters, String>;
}

/// Captured identity of the caller crossing into the PermissionController timeout endpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OneTimeTimeoutCaller {
    /// Binder UID captured before any owner clears the inbound identity.
    pub uid: u32,
    /// Binder PID captured with the UID; one-way calls may report zero.
    pub pid: i32,
}

/// Permission-owner authorization of `REVOKE_RUNTIME_PERMISSIONS` for this exact Binder caller.
pub trait OneTimeTimeoutCallerAuthorizer: Send + Sync + 'static {
    /// Returns `false` when the caller does not hold the required Android permission.
    fn may_notify_one_time_timeout(&self, caller: OneTimeTimeoutCaller) -> Result<bool, String>;
}

/// Owner-specific in-process shape of the `android.perm` timeout notification.
///
/// A user-scoped Binder client implements this contract. The system-server host is responsible
/// for resolving the PermissionController component for the target user, just as
/// `PermissionControllerManager` does in API 34.
pub trait OneTimePermissionTimeoutDelivery: Send + Sync + 'static {
    /// Delivers the timeout only when this client is bound for `user_id`.
    fn notify_one_time_permission_session_timeout(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<(), String>;
}

/// One Native PermissionController one-time authority for the user of its bound component.
pub struct OneTimePermissionControllerOwner {
    user_id: u32,
    executor: OneTimeTimeoutExecutor,
    session_ids: Arc<dyn OneTimeSessionIdSource>,
}

impl OneTimePermissionControllerOwner {
    /// Creates a production owner using the platform entropy source used for stats IDs.
    pub fn new(user_id: u32, executor: OneTimeTimeoutExecutor) -> Self {
        Self::with_session_id_source(user_id, executor, Arc::new(SystemOneTimeSessionIdSource))
    }

    /// Creates the same owner with an explicit ID source supplied by its process host.
    pub fn with_session_id_source(
        user_id: u32,
        executor: OneTimeTimeoutExecutor,
        session_ids: Arc<dyn OneTimeSessionIdSource>,
    ) -> Self {
        Self {
            user_id,
            executor,
            session_ids,
        }
    }

    /// Executes `PermissionControllerServiceImpl.onOneTimePermissionSessionTimeout`.
    pub fn on_one_time_permission_session_timeout(
        &self,
        package_name: &str,
    ) -> Result<OneTimeTimeoutPlan, ExecutionError> {
        self.executor.execute_with_session_id_source(
            self.user_id,
            package_name,
            self.session_ids.as_ref(),
        )
    }

    /// Android user to which this bound PermissionController component belongs.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }
}

/// Failure returned by the owner-specific timeout boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OneTimeTimeoutEntryError {
    /// The Permission owner could not decide the caller's Android permission.
    Authorization(String),
    /// The caller lacks `REVOKE_RUNTIME_PERMISSIONS`.
    Security {
        /// Original Binder calling UID denied by Permission.
        uid: u32,
    },
    /// A required owner snapshot, mutation, DeviceConfig read, or session operation failed.
    Execution(ExecutionError),
}

impl fmt::Display for OneTimeTimeoutEntryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Authorization(error) => {
                write!(
                    formatter,
                    "cannot authorize one-time timeout caller: {error}"
                )
            }
            Self::Security { uid } => write!(
                formatter,
                "uid {uid} lacks android.permission.REVOKE_RUNTIME_PERMISSIONS"
            ),
            Self::Execution(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for OneTimeTimeoutEntryError {}

/// Timeout entry usable by either the dedicated Binder facade or an explicitly authenticated
/// in-process host. It owns no thread, queue, or cross-user resolver.
pub struct OneTimePermissionControllerTimeoutEndpoint {
    owner: Arc<OneTimePermissionControllerOwner>,
    authorizer: Arc<dyn OneTimeTimeoutCallerAuthorizer>,
}

impl OneTimePermissionControllerTimeoutEndpoint {
    /// Joins the user-scoped owner with Permission's live caller authorizer.
    pub fn new(
        owner: Arc<OneTimePermissionControllerOwner>,
        authorizer: Arc<dyn OneTimeTimeoutCallerAuthorizer>,
    ) -> Self {
        Self { owner, authorizer }
    }

    /// Enforces the original `PermissionControllerService` callback permission and runs owner
    /// work synchronously on the caller's Binder thread.
    pub fn notify_one_time_permission_session_timeout(
        &self,
        caller: OneTimeTimeoutCaller,
        package_name: &str,
    ) -> Result<(), OneTimeTimeoutEntryError> {
        let permitted = self
            .authorizer
            .may_notify_one_time_timeout(caller)
            .map_err(OneTimeTimeoutEntryError::Authorization)?;
        if !permitted {
            return Err(OneTimeTimeoutEntryError::Security { uid: caller.uid });
        }
        self.owner
            .on_one_time_permission_session_timeout(package_name)
            .map(|_| ())
            .map_err(OneTimeTimeoutEntryError::Execution)
    }
}
