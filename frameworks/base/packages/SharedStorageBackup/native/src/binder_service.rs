// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Generated Native OBB AIDL facade for the SharedStorageBackup application service.

use crate::{
    NativeObbAuthority, ObbAuthorityError, ObbBackupRequest, ObbCallerIdentity, ObbFileType,
    ObbRestoreRequest, ObbSubmissionCancellation, ObbTerminalStatus,
};
use binder::{DeathRecipient, IBinder, Interface, ParcelFileDescriptor, SpIBinder, Strong, ThreadState};
use native_shared_storage_backup_aidl::aidl::com::android::sharedstoragebackup::nativeobb::INativeObbBackupService::{
    BnNativeObbBackupService, INativeObbBackupService,
};
use native_shared_storage_backup_aidl::aidl::com::android::sharedstoragebackup::nativeobb::INativeObbOperationCallback::INativeObbOperationCallback;
use native_shared_storage_backup_aidl::aidl::com::android::sharedstoragebackup::nativeobb::NativeObbBackupRequest::NativeObbBackupRequest;
use native_shared_storage_backup_aidl::aidl::com::android::sharedstoragebackup::nativeobb::NativeObbRestoreRequest::NativeObbRestoreRequest;
use std::fs::File;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// Exact API-34 system application package that owns the OBB service component.
pub const PACKAGE_NAME: &str = "com.android.sharedstoragebackup";
/// Explicit service class bound by Backup through the D03 system-user connection.
pub const SERVICE_CLASS: &str = "com.android.sharedstoragebackup.ObbBackupService";
/// Signature permission required by the component and rechecked against the live Binder caller.
pub const REQUIRED_BIND_PERMISSION: &str = "android.permission.CONFIRM_FULL_BACKUP";
/// User in which the privileged SharedStorageBackup service is explicitly bound.
pub const SYSTEM_USER_ID: i32 = 0;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct DeathLease {
    binder: SpIBinder,
    recipient: Option<DeathRecipient>,
}

impl Drop for DeathLease {
    fn drop(&mut self) {
        if let Some(mut recipient) = self.recipient.take() {
            let _ = self.binder.unlink_to_death(&mut recipient);
        }
    }
}

struct BinderTerminalState {
    callback: Strong<dyn INativeObbOperationCallback>,
    lease: DeathLease,
}

struct BinderTerminalGate {
    user_id: i32,
    operation_id: u64,
    state: Mutex<Option<BinderTerminalState>>,
}

impl BinderTerminalGate {
    fn complete(&self, status: ObbTerminalStatus) {
        let state = lock_unpoisoned(&self.state).take();
        if let Some(state) = state {
            let _ = state.callback.r#onTerminal(
                self.user_id,
                self.operation_id as i64,
                terminal_to_wire(status),
            );
            drop(state.lease);
        }
    }
}

/// Generated Native OBB Binder facade that preserves the captured caller identity and delegates
/// package, storage, token, cancellation, and terminal ownership to [`NativeObbAuthority`].
pub struct NativeObbBinder {
    authority: Arc<NativeObbAuthority>,
}

impl NativeObbBinder {
    /// Publishes the authority through the owner-specific generated AIDL service implementation.
    ///
    /// The caller must register this Binder only for the exact privileged system-user component;
    /// every transaction still performs live UID/PID and permission validation in the authority.
    pub fn new_binder(authority: Arc<NativeObbAuthority>) -> Strong<dyn INativeObbBackupService> {
        BnNativeObbBackupService::new_binder(Self { authority }, binder::BinderFeatures::default())
    }

    fn caller() -> ObbCallerIdentity {
        ObbCallerIdentity {
            uid: ThreadState::get_calling_uid(),
            pid: ThreadState::get_calling_pid(),
        }
    }

    fn terminal_gate(
        &self,
        user_id: i32,
        operation_id: u64,
        callback: &Strong<dyn INativeObbOperationCallback>,
    ) -> Result<(Arc<BinderTerminalGate>, Arc<ObbSubmissionCancellation>), binder::Status> {
        let submission = Arc::new(ObbSubmissionCancellation::default());
        let callback_binder = callback.as_binder();
        let recipient = if callback_binder.is_remote() {
            let weak_authority: Weak<NativeObbAuthority> = Arc::downgrade(&self.authority);
            let death_submission = Arc::clone(&submission);
            let mut recipient = DeathRecipient::new(move || {
                death_submission.mark_callback_binder_died();
                if let Some(authority) = weak_authority.upgrade() {
                    authority.callback_binder_died(user_id, operation_id);
                }
            });
            let mut linked = callback_binder.clone();
            linked.link_to_death(&mut recipient).map_err(|status| {
                binder::Status::new_exception_str(
                    binder::ExceptionCode::ILLEGAL_STATE,
                    Some(format!("link OBB callback death: {status:?}")),
                )
            })?;
            Some(recipient)
        } else {
            None
        };
        Ok((
            Arc::new(BinderTerminalGate {
                user_id,
                operation_id,
                state: Mutex::new(Some(BinderTerminalState {
                    callback: callback.clone(),
                    lease: DeathLease {
                        binder: callback_binder,
                        recipient,
                    },
                })),
            }),
            submission,
        ))
    }

    fn duplicate_file(descriptor: &ParcelFileDescriptor) -> Result<File, binder::Status> {
        descriptor.as_ref().try_clone().map_err(|error| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE,
                Some(format!("duplicate OBB stream descriptor: {error}")),
            )
        })
    }
}

impl Interface for NativeObbBinder {}

impl INativeObbBackupService for NativeObbBinder {
    fn r#isUserReady(&self, user_id: i32) -> binder::Result<bool> {
        Ok(self
            .authority
            .is_user_ready_for_caller(Self::caller(), user_id)
            .unwrap_or(false))
    }

    fn r#backupObbs(
        &self,
        request: &NativeObbBackupRequest,
        output: &ParcelFileDescriptor,
        callback: &Strong<dyn INativeObbOperationCallback>,
    ) -> binder::Result<()> {
        let operation_id = u64::try_from(request.r#operationId).unwrap_or_default();
        let (gate, submission) = self.terminal_gate(request.r#userId, operation_id, callback)?;
        let output = match Self::duplicate_file(output) {
            Ok(output) => output,
            Err(_) => {
                gate.complete(ObbTerminalStatus::IoFailure);
                return Ok(());
            }
        };
        let terminal_gate = Arc::clone(&gate);
        let result = self.authority.backup_obbs_with_submission(
            Self::caller(),
            ObbBackupRequest {
                operation_id,
                user_id: request.r#userId,
                package_name: request.r#packageName.clone(),
            },
            output,
            Box::new(move |status| terminal_gate.complete(status)),
            Some(submission),
        );
        if let Err(error) = result {
            gate.complete(error.terminal_status());
        }
        Ok(())
    }

    fn r#restoreObbFile(
        &self,
        request: &NativeObbRestoreRequest,
        input: &ParcelFileDescriptor,
        callback: &Strong<dyn INativeObbOperationCallback>,
    ) -> binder::Result<()> {
        let operation_id = u64::try_from(request.r#operationId).unwrap_or_default();
        let (gate, submission) = self.terminal_gate(request.r#userId, operation_id, callback)?;
        if request.r#fileSize < 0 || request.r#mode < 0 || request.r#modifiedTimeSeconds < 0 {
            gate.complete(ObbTerminalStatus::InvalidRequest);
            return Ok(());
        }
        let input = match Self::duplicate_file(input) {
            Ok(input) => input,
            Err(_) => {
                gate.complete(ObbTerminalStatus::IoFailure);
                return Ok(());
            }
        };
        let terminal_gate = Arc::clone(&gate);
        let result = self.authority.restore_obb_file_with_submission(
            Self::caller(),
            ObbRestoreRequest {
                operation_id,
                user_id: request.r#userId,
                package_name: request.r#packageName.clone(),
                path: request.r#relativePath.clone(),
                size: request.r#fileSize as u64,
                file_type: match request.r#fileType {
                    1 => ObbFileType::File,
                    2 => ObbFileType::Directory,
                    _ => {
                        gate.complete(ObbTerminalStatus::InvalidRequest);
                        return Ok(());
                    }
                },
                mode: request.r#mode as u64,
                modified_time_seconds: request.r#modifiedTimeSeconds as u64,
            },
            input,
            Box::new(move |status| terminal_gate.complete(status)),
            Some(submission),
        );
        if let Err(error) = result {
            gate.complete(error.terminal_status());
        }
        Ok(())
    }

    fn r#cancelOperation(
        &self,
        user_id: i32,
        operation_id: i64,
        reason: i32,
    ) -> binder::Result<()> {
        let operation_id = u64::try_from(operation_id).map_err(|_| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_ARGUMENT,
                Some::<&str>("negative OBB operation ID"),
            )
        })?;
        let reason = match reason {
            -6 => ObbTerminalStatus::Cancelled,
            -7 => ObbTerminalStatus::TimedOut,
            -8 => ObbTerminalStatus::BinderDied,
            -9 => ObbTerminalStatus::UserStopped,
            _ => {
                return Err(binder::Status::new_exception_str(
                    binder::ExceptionCode::ILLEGAL_ARGUMENT,
                    Some::<&str>("invalid OBB cancellation reason"),
                ));
            }
        };
        self.authority
            .cancel_operation_for_caller(Self::caller(), user_id, operation_id, reason)
            .map_err(authority_error_to_binder)?;
        Ok(())
    }

    fn r#stopUser(&self, user_id: i32) -> binder::Result<()> {
        self.authority
            .stop_user_for_caller(Self::caller(), user_id)
            .map_err(authority_error_to_binder)?;
        Ok(())
    }
}

fn authority_error_to_binder(error: ObbAuthorityError) -> binder::Status {
    let exception = match &error {
        ObbAuthorityError::PermissionDenied => binder::ExceptionCode::SECURITY,
        ObbAuthorityError::InvalidRequest(_) | ObbAuthorityError::DuplicateOperation => {
            binder::ExceptionCode::ILLEGAL_ARGUMENT
        }
        ObbAuthorityError::PackageUnavailable(_)
        | ObbAuthorityError::StorageUnavailable(_)
        | ObbAuthorityError::Lifecycle(_) => binder::ExceptionCode::ILLEGAL_STATE,
    };
    binder::Status::new_exception_str(exception, Some::<String>(error.to_string()))
}

fn terminal_to_wire(status: ObbTerminalStatus) -> i32 {
    match status {
        ObbTerminalStatus::Success => 0,
        ObbTerminalStatus::InvalidRequest => -1,
        ObbTerminalStatus::PermissionDenied => -2,
        ObbTerminalStatus::PackageUnavailable => -3,
        ObbTerminalStatus::StorageUnavailable => -4,
        ObbTerminalStatus::IoFailure => -5,
        ObbTerminalStatus::Cancelled => -6,
        ObbTerminalStatus::TimedOut => -7,
        ObbTerminalStatus::BinderDied => -8,
        ObbTerminalStatus::UserStopped => -9,
    }
}
