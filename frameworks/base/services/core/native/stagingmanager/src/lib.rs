// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/StagingManager.java
// Copyright (C) 2018 The Android Open Source Project

//! Android 14 `com.android.server.pm.StagingManager` owner.
//!
//! PackageInstaller continues to own the staged session graph and its persistence. This module
//! consumes immutable generations supplied by that owner and retains only StagingManager's own
//! boot/failure bookkeeping. External state remains with apexd, vold, Rollback, Package, User and
//! Power through mandatory owner-specific endpoints.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_staging_manager;
#[cfg(not(native_services_image))]
extern crate native_package_installer;

use crate::native_package_installer::{InstalledSession, SessionInstallWork, SessionSetWork};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

pub const INSTALL_APEX: i32 = 0x0002_0000;
pub const INSTALL_ENABLE_ROLLBACK: i32 = 0x0004_0000;
pub const INSTALL_REASON_ROLLBACK: i32 = 5;
pub const INSTALL_FAILED_INTERNAL_ERROR: i32 = -110;
pub const INSTALL_FAILED_VERIFICATION_FAILURE: i32 = -22;
pub const INSTALL_ACTIVATION_FAILED: i32 = -128;
pub const CHECKPOINT_BOOT_ATTEMPTS: i32 = 2;

const INVALID_SESSION_ID: i32 = -1;
const FAILURE_REASON_RELATIVE_PATH: &str = "metadata/staged-install/failure_reason.txt";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApexSessionState {
    Unknown,
    Staged,
    Activated,
    Success,
    ActivationFailed,
    Reverted,
    RevertInProgress,
    RevertFailed,
}

impl ApexSessionState {
    fn failed(self) -> bool {
        matches!(
            self,
            Self::Unknown
                | Self::ActivationFailed
                | Self::Reverted
                | Self::RevertInProgress
                | Self::RevertFailed
        )
    }

    fn applied(self) -> bool {
        matches!(self, Self::Activated | Self::Success)
    }

    fn finalized(self) -> bool {
        matches!(
            self,
            Self::Unknown | Self::ActivationFailed | Self::Success | Self::Reverted
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApexSessionStatus {
    pub session_id: i32,
    pub state: ApexSessionState,
    pub error_message: String,
    pub crashing_native_process: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApexSubmission {
    pub session_id: i32,
    pub child_session_ids: Vec<i32>,
    pub rollback_id: i32,
    pub is_rollback: bool,
    pub has_rollback_enabled: bool,
}

/// The mature apexd authority. Implementations are thin clients of `IApexService`.
pub trait StagingManagerApexEndpoint: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn submit_staged_session(&self, submission: &ApexSubmission) -> Result<(), String>;
    fn mark_staged_session_ready(&self, session_id: i32) -> Result<(), String>;
    fn session(&self, session_id: i32) -> Result<Option<ApexSessionStatus>, String>;
    fn sessions(&self) -> Result<Vec<ApexSessionStatus>, String>;
    fn abort_staged_session(&self, session_id: i32) -> Result<(), String>;
    fn revert_active_sessions(&self) -> Result<(), String>;
    fn mark_staged_session_successful(&self, session_id: i32) -> Result<(), String>;
    fn mark_boot_completed(&self) -> Result<(), String>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CheckpointStatus {
    pub supported: bool,
    pub needed: bool,
}

/// The mature vold checkpoint authority. StagingManager uses status/start/abort for staged install;
/// AMS alone owns the boot-success commit sequencing point.
pub trait StagingManagerCheckpointEndpoint: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn status(&self) -> Result<CheckpointStatus, String>;
    fn start(&self, boot_attempts: i32) -> Result<(), String>;
    /// Retained only for the frozen checkpoint adapter contract. StagingManager has no legal call
    /// site; boot-success commit belongs to AMS and Storage/vold.
    #[deprecated(note = "checkpoint commit is AMS-owned and must not be called by StagingManager")]
    fn commit(&self) -> Result<(), String>;
    fn abort(&self, reason: &str, retry: bool) -> Result<(), String>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageDataIdentity {
    pub package_name: String,
    pub installed_user_ids: Vec<i32>,
    pub app_id: i32,
    pub ce_data_inode: i64,
    pub se_info: String,
}

/// Package/User facts used by StagingManager after apexd activation. No fact is cached here.
pub trait StagingManagerPackageEndpoint: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn all_user_ids(&self) -> Result<Vec<i32>, String>;
    fn apk_in_apex_install_error(&self, apex_package_name: &str) -> Result<Option<String>, String>;
    fn apks_in_apex(&self, apex_package_name: &str) -> Result<Vec<String>, String>;
    fn package_data_identity(
        &self,
        package_name: &str,
        all_user_ids: &[i32],
    ) -> Result<Option<PackageDataIdentity>, String>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RollbackDataRequest {
    pub package_name: String,
    pub user_ids: Vec<i32>,
    pub app_id: i32,
    pub ce_data_inode: i64,
    pub se_info: Option<String>,
    pub token: i32,
}

/// RollbackManagerInternal's exact StagingManager-facing local endpoint.
pub trait StagingManagerRollbackEndpoint: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn notify_staged_session(&self, session_id: i32) -> Result<i32, String>;
    fn rollback_id_for_commit_session(&self, session_id: i32) -> Result<i32, String>;
    fn snapshot_and_restore_user_data(&self, request: RollbackDataRequest) -> Result<(), String>;
}

pub trait StagingManagerPowerEndpoint: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn reboot(&self, reason: Option<&str>) -> Result<(), String>;
}

pub trait StagingManagerDiagnostics: Send + Sync {
    fn wtf(&self, message: &str);
    fn log_apex_revert(&self, failed_package_names: &[String], native_failure_reason: &str);
}

/// RuntimeInit/AMS owner edge used only by API-34 `Slog.wtf(..., system=true)` diagnostics.
///
/// The implementation owns asynchronous system-server WTF handling and its DropBox/reporting
/// policy. StagingManager neither interprets its result nor turns it into recovery state.
pub trait StagingManagerWtfReporter: Send + Sync {
    fn report_system_server_wtf(&self, tag: &str, message: &str) -> Result<(), String>;
}

pub struct NativeStagingManagerDependencies {
    /// Android root used to resolve `/metadata/staged-install/failure_reason.txt`.
    pub android_root: PathBuf,
    pub apex: Arc<dyn StagingManagerApexEndpoint>,
    pub checkpoint: Arc<dyn StagingManagerCheckpointEndpoint>,
    pub package: Arc<dyn StagingManagerPackageEndpoint>,
    pub rollback: Arc<dyn StagingManagerRollbackEndpoint>,
    pub power: Arc<dyn StagingManagerPowerEndpoint>,
    pub diagnostics: Arc<dyn StagingManagerDiagnostics>,
}

/// Dependencies reached by API-34 `StagingManager` even when PackageInstaller restores no staged
/// roots.  The empty restore still queries apexd and vold checkpoint state; it does not enter
/// Package, RollbackManagerInternal, or PowerManagerInternal.
pub struct NativeStagingManagerBootDependencies {
    /// Android root used to resolve `/metadata/staged-install/failure_reason.txt`.
    pub android_root: PathBuf,
    pub apex: Arc<dyn StagingManagerApexEndpoint>,
    pub checkpoint: Arc<dyn StagingManagerCheckpointEndpoint>,
}

struct StagingManagerOperationEndpoints {
    package: Arc<dyn StagingManagerPackageEndpoint>,
    rollback: Arc<dyn StagingManagerRollbackEndpoint>,
    power: Arc<dyn StagingManagerPowerEndpoint>,
    diagnostics: Arc<dyn StagingManagerDiagnostics>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GenerationPhase {
    Submitted,
    Ready,
    Resuming,
}

#[derive(Clone, Debug)]
struct GenerationState {
    generation: u64,
    phase: GenerationPhase,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum BootCompletionPhase {
    #[default]
    Pending,
    InProgress,
    Complete,
}

#[derive(Default)]
struct RuntimeState {
    next_generation: u64,
    generations: BTreeMap<i32, GenerationState>,
    successful_staged_session_ids: Vec<i32>,
    failed_package_names: Vec<String>,
    native_failure_reason: String,
    boot_completion: BootCompletionPhase,
    shutdown: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StagedVerificationToken {
    session_id: i32,
    generation: u64,
    contains_apex: bool,
}

impl StagedVerificationToken {
    pub fn session_id(&self) -> i32 {
        self.session_id
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StagedResumeToken {
    session_id: i32,
    generation: u64,
    contains_apex: bool,
    checkpoint: CheckpointStatus,
}

impl StagedResumeToken {
    pub fn session_id(&self) -> i32 {
        self.session_id
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StagedSessionFailure {
    pub session_id: i32,
    pub error_code: i32,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StagedBootPlan {
    /// Non-ready generations must restart PackageInstaller's existing verification path only
    /// after ACTION_BOOT_COMPLETED, matching API 34.
    pub reverify_after_boot_completed: Vec<i32>,
    /// The caller durably applies these failures to PackageInstaller before starting any APK work.
    pub failures: Vec<StagedSessionFailure>,
    /// Ready generations which may enter PackageInstallSessionAuthority in this order.
    pub resumes: Vec<StagedResumeToken>,
    /// Batch-wide action already issued by the real checkpoint/Power authority. No later root may
    /// enter Package once this is non-None.
    pub terminal_action: StagingManagerTerminalAction,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum StagingManagerTerminalAction {
    #[default]
    None,
    AbortRequested,
    RebootRequested,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StagedResumeFailureResult {
    pub failure: StagedSessionFailure,
    pub terminal_action: StagingManagerTerminalAction,
}

/// Single Native owner for API-34 `StagingManager`.
pub struct NativeStagingManager {
    failure_reason_file: PathBuf,
    boot_failure_reason: Option<String>,
    apex: Arc<dyn StagingManagerApexEndpoint>,
    checkpoint: Arc<dyn StagingManagerCheckpointEndpoint>,
    operation_endpoints: Mutex<Option<Arc<StagingManagerOperationEndpoints>>>,
    state: Mutex<RuntimeState>,
}

impl NativeStagingManager {
    pub fn new(dependencies: NativeStagingManagerDependencies) -> Result<Arc<Self>, String> {
        let NativeStagingManagerDependencies {
            android_root,
            apex,
            checkpoint,
            package,
            rollback,
            power,
            diagnostics,
        } = dependencies;
        let manager = Self::new_for_boot_restore(NativeStagingManagerBootDependencies {
            android_root,
            apex,
            checkpoint,
        })?;
        manager.attach_operation_endpoints(package, rollback, power, diagnostics)?;
        Ok(manager)
    }

    /// Constructs the original StagingManager owner for the current empty-session boot path.
    /// Operation-only owners must be attached as one atomic edge before any non-empty staged root
    /// can enter verification or recovery.
    pub fn new_for_boot_restore(
        dependencies: NativeStagingManagerBootDependencies,
    ) -> Result<Arc<Self>, String> {
        if !dependencies.android_root.is_absolute() {
            return Err("StagingManager requires an absolute Android root".to_owned());
        }
        let failure_reason_file = dependencies.android_root.join(FAILURE_REASON_RELATIVE_PATH);
        // API 34 deliberately ignores every constructor-time FileReader/readLine failure. The
        // file is only a best-effort diagnostic for a preceding checkpoint abort; it may not
        // prevent StagingManager from becoming the recovery authority in this boot.
        let boot_failure_reason = read_failure_reason(&failure_reason_file).ok().flatten();
        Ok(Arc::new(Self {
            failure_reason_file,
            boot_failure_reason,
            apex: dependencies.apex,
            checkpoint: dependencies.checkpoint,
            operation_endpoints: Mutex::new(None),
            state: Mutex::new(RuntimeState::default()),
        }))
    }

    pub fn attach_operation_endpoints(
        &self,
        package: Arc<dyn StagingManagerPackageEndpoint>,
        rollback: Arc<dyn StagingManagerRollbackEndpoint>,
        power: Arc<dyn StagingManagerPowerEndpoint>,
        diagnostics: Arc<dyn StagingManagerDiagnostics>,
    ) -> Result<(), String> {
        let mut slot = self
            .operation_endpoints
            .lock()
            .map_err(|_| "StagingManager operation attachment lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("StagingManager operation endpoints were already attached".to_owned());
        }
        *slot = Some(Arc::new(StagingManagerOperationEndpoints {
            package,
            rollback,
            power,
            diagnostics,
        }));
        Ok(())
    }

    fn operation_endpoints(&self) -> Result<Arc<StagingManagerOperationEndpoints>, String> {
        self.operation_endpoints
            .lock()
            .map_err(|_| "StagingManager operation attachment lock is poisoned".to_owned())?
            .as_ref()
            .cloned()
            .ok_or_else(|| "StagingManager operation endpoints are not attached".to_owned())
    }

    /// Fail-closed composition barrier. It performs no mutation and must pass before the manager
    /// is attached to PackageInstallSessionAuthority.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.check_live()?;
        self.apex.ensure_ready()?;
        self.checkpoint.ensure_ready()?;
        let endpoints = self.operation_endpoints()?;
        endpoints.package.ensure_ready()?;
        endpoints.rollback.ensure_ready()?;
        endpoints.power.ensure_ready()
    }

    /// Readiness for PackageInstaller's final recovered-session pass. API 34 queries vold
    /// checkpoint state and apexd sessions even for an empty list; Package, Rollback and Power
    /// are reached only when at least one recovered staged root is processed.
    pub fn ensure_restore_ready(&self, has_staged_roots: bool) -> Result<(), String> {
        self.check_live()?;
        self.apex.ensure_ready()?;
        self.checkpoint.ensure_ready()?;
        if has_staged_roots {
            let endpoints = self.operation_endpoints()?;
            endpoints.package.ensure_ready()?;
            endpoints.rollback.ensure_ready()?;
            endpoints.power.ensure_ready()?;
        }
        Ok(())
    }

    /// Staged-only continuation after common APK/APEX validation succeeds.
    ///
    /// The returned token is not session state. PackageInstaller must durably set `sessionReady`
    /// and then call [`Self::finish_pre_reboot_verification`], preserving API-34's deliberate
    /// PackageInstaller-ready-before-apexd-ready crash ordering.
    pub fn begin_pre_reboot_verification(
        &self,
        sessions: &SessionSetWork,
    ) -> Result<StagedVerificationToken, StagedSessionFailure> {
        let facts = validate_staged_session_set(sessions).map_err(|message| {
            failure(
                sessions.root_session_id,
                INSTALL_FAILED_VERIFICATION_FAILURE,
                message,
            )
        })?;
        if sessions.sessions[0].session_ready {
            return Err(failure(
                facts.session_id,
                INSTALL_FAILED_VERIFICATION_FAILURE,
                "staged session is already ready".to_owned(),
            ));
        }
        self.ensure_ready().map_err(|message| {
            failure(
                sessions.root_session_id,
                INSTALL_FAILED_INTERNAL_ERROR,
                message,
            )
        })?;
        let endpoints = self.operation_endpoints().map_err(|message| {
            failure(
                sessions.root_session_id,
                INSTALL_FAILED_INTERNAL_ERROR,
                message,
            )
        })?;

        let rollback_id = if facts.enable_rollback {
            // API 34 logs and continues when enabling rollback fails.
            match endpoints.rollback.notify_staged_session(facts.session_id) {
                Ok(id) => id,
                Err(error) => {
                    log::error!(
                        "Failed to notify RollbackManager for staged session {}: {error}",
                        facts.session_id
                    );
                    -1
                }
            }
        } else if facts.is_rollback {
            endpoints
                .rollback
                .rollback_id_for_commit_session(facts.session_id)
                .map_err(|message| {
                    failure(
                        facts.session_id,
                        INSTALL_FAILED_VERIFICATION_FAILURE,
                        message,
                    )
                })?
        } else {
            -1
        };

        if facts.contains_apex {
            let submission = ApexSubmission {
                session_id: facts.session_id,
                child_session_ids: facts.apex_child_session_ids,
                rollback_id,
                is_rollback: facts.is_rollback,
                has_rollback_enabled: !facts.is_rollback && rollback_id != -1,
            };
            self.apex
                .submit_staged_session(&submission)
                .map_err(|message| {
                    failure(
                        facts.session_id,
                        INSTALL_FAILED_VERIFICATION_FAILURE,
                        format!("apexd verification failed: {message}"),
                    )
                })?;
        }

        let checkpoint = self.checkpoint.status().map_err(|message| {
            self.abort_submitted_apex(facts.session_id, facts.contains_apex);
            failure(
                facts.session_id,
                INSTALL_FAILED_INTERNAL_ERROR,
                format!("Can't query fs-checkpoint status: {message}"),
            )
        })?;
        if checkpoint.supported {
            self.checkpoint
                .start(CHECKPOINT_BOOT_ATTEMPTS)
                .map_err(|message| {
                    self.abort_submitted_apex(facts.session_id, facts.contains_apex);
                    failure(
                        facts.session_id,
                        INSTALL_FAILED_INTERNAL_ERROR,
                        format!("Failed to start filesystem checkpoint: {message}"),
                    )
                })?;
        }

        let generation = self
            .insert_generation(facts.session_id, facts.contains_apex, checkpoint)
            .map_err(|message| {
                self.abort_submitted_apex(facts.session_id, facts.contains_apex);
                failure(facts.session_id, INSTALL_FAILED_INTERNAL_ERROR, message)
            })?;
        Ok(StagedVerificationToken {
            session_id: facts.session_id,
            generation,
            contains_apex: facts.contains_apex,
        })
    }

    pub fn finish_pre_reboot_verification(
        &self,
        token: StagedVerificationToken,
        package_installer_ready_is_durable: bool,
    ) -> Result<(), StagedSessionFailure> {
        self.ensure_generation(
            token.session_id,
            token.generation,
            GenerationPhase::Submitted,
        )
        .map_err(|message| failure(token.session_id, INSTALL_FAILED_INTERNAL_ERROR, message))?;
        if !package_installer_ready_is_durable {
            self.remove_generation(token.session_id, token.generation);
            self.abort_submitted_apex(token.session_id, token.contains_apex);
            return Err(failure(
                token.session_id,
                INSTALL_FAILED_INTERNAL_ERROR,
                "PackageInstaller did not durably mark the staged session ready".to_owned(),
            ));
        }
        if token.contains_apex {
            if let Err(message) = self.apex.mark_staged_session_ready(token.session_id) {
                self.remove_generation(token.session_id, token.generation);
                self.abort_submitted_apex(token.session_id, true);
                return Err(failure(
                    token.session_id,
                    INSTALL_FAILED_VERIFICATION_FAILURE,
                    format!("Failed to mark apexd session as ready: {message}"),
                ));
            }
        }
        self.set_phase(token.session_id, token.generation, GenerationPhase::Ready)
            .map_err(|message| failure(token.session_id, INSTALL_FAILED_INTERNAL_ERROR, message))
    }

    /// Computes the API-34 reboot recovery plan from fresh PackageInstaller and apexd snapshots.
    /// The manager retains neither snapshot after this call.
    pub fn restore_sessions(
        &self,
        sessions: &[SessionSetWork],
        is_device_upgrading: bool,
    ) -> Result<StagedBootPlan, String> {
        self.ensure_restore_ready(!sessions.is_empty())?;
        let mut facts = Vec::with_capacity(sessions.len());
        for session in sessions {
            facts.push(validate_staged_session_set(session)?);
        }
        if is_device_upgrading {
            return Ok(StagedBootPlan {
                reverify_after_boot_completed: Vec::new(),
                failures: facts
                    .into_iter()
                    .map(|facts| {
                        failure(
                            facts.session_id,
                            INSTALL_ACTIVATION_FAILED,
                            "Build fingerprint has changed".to_owned(),
                        )
                    })
                    .collect(),
                resumes: Vec::new(),
                terminal_action: StagingManagerTerminalAction::None,
            });
        }
        let checkpoint = self.checkpoint.status()?;
        if sessions.len() > 1 && !checkpoint.supported {
            return Err(
                "Detected multiple staged sessions on a device without fs-checkpoint support"
                    .to_owned(),
            );
        }

        let statuses = self
            .apex
            .sessions()?
            .into_iter()
            .map(|status| (status.session_id, status))
            .collect::<BTreeMap<_, _>>();
        let mut reverify = Vec::new();
        let mut failures = Vec::new();
        let mut ready = Vec::new();
        let mut has_failed_apex = false;
        let mut has_applied_apex = false;

        for (session, facts) in sessions.iter().zip(facts.iter()) {
            let root = session
                .sessions
                .first()
                .expect("validated staged set has a root");
            if !root.session_ready {
                reverify.push(facts.session_id);
                continue;
            }
            if facts.contains_apex {
                match statuses.get(&facts.session_id) {
                    None => {
                        has_failed_apex = true;
                        failures.push(failure(
                            facts.session_id,
                            INSTALL_ACTIVATION_FAILED,
                            "apexd did not know a staged session expected to be activated"
                                .to_owned(),
                        ));
                        continue;
                    }
                    Some(status) if status.state.failed() => {
                        has_failed_apex = true;
                        self.record_apex_revert_failure(session, status);
                        let reason = self.reason_for_revert(&status.crashing_native_process);
                        let message = if !reason.is_empty() {
                            format!("APEX activation failed. Reason: {reason}")
                        } else if !status.error_message.is_empty() {
                            format!("APEX activation failed. Error: {}", status.error_message)
                        } else {
                            "APEX activation failed.".to_owned()
                        };
                        failures.push(failure(
                            facts.session_id,
                            INSTALL_ACTIVATION_FAILED,
                            message,
                        ));
                        continue;
                    }
                    Some(status) if status.state.applied() => has_applied_apex = true,
                    Some(status) if status.state == ApexSessionState::Staged => {
                        has_failed_apex = true;
                        failures.push(failure(
                            facts.session_id,
                            INSTALL_ACTIVATION_FAILED,
                            format!(
                                "Staged session {} at boot neither activated nor failed",
                                facts.session_id
                            ),
                        ));
                        continue;
                    }
                    Some(_) => {
                        has_failed_apex = true;
                        failures.push(failure(
                            facts.session_id,
                            INSTALL_ACTIVATION_FAILED,
                            "Impossible apexd session state".to_owned(),
                        ));
                        continue;
                    }
                }
            }
            ready.push((session, facts));
        }

        if has_applied_apex && has_failed_apex {
            let terminal_action =
                self.abort_checkpoint("Found both applied and failed apex sessions", checkpoint)?;
            return Ok(StagedBootPlan {
                reverify_after_boot_completed: reverify,
                failures,
                resumes: Vec::new(),
                terminal_action,
            });
        }
        if has_failed_apex {
            let failed_ids = failures
                .iter()
                .map(|failure| failure.session_id)
                .collect::<BTreeSet<_>>();
            for (_, facts) in ready {
                if !failed_ids.contains(&facts.session_id) {
                    failures.push(failure(
                        facts.session_id,
                        INSTALL_ACTIVATION_FAILED,
                        "Another apex session failed".to_owned(),
                    ));
                }
            }
            return Ok(StagedBootPlan {
                reverify_after_boot_completed: reverify,
                failures,
                resumes: Vec::new(),
                terminal_action: StagingManagerTerminalAction::None,
            });
        }

        let mut resumes = Vec::with_capacity(ready.len());
        for (_, facts) in ready {
            if checkpoint.supported && !checkpoint.needed {
                let mut message = format!(
                    "Reverting back to safe state. Marking {} as failed.",
                    facts.session_id
                );
                let reason = self.reason_for_revert("");
                if !reason.is_empty() {
                    message.push_str(" Reason for revert: ");
                    message.push_str(&reason);
                }
                failures.push(failure(
                    facts.session_id,
                    INSTALL_FAILED_INTERNAL_ERROR,
                    message,
                ));
                continue;
            }
            let generation =
                self.insert_generation(facts.session_id, facts.contains_apex, checkpoint)?;
            self.set_phase(facts.session_id, generation, GenerationPhase::Resuming)?;
            resumes.push(StagedResumeToken {
                session_id: facts.session_id,
                generation,
                contains_apex: facts.contains_apex,
                checkpoint,
            });
        }
        Ok(StagedBootPlan {
            reverify_after_boot_completed: reverify,
            failures,
            resumes,
            terminal_action: StagingManagerTerminalAction::None,
        })
    }

    /// Performs the per-root API-34 APK-in-APEX, duplicate-package and Rollback preparation after
    /// the batch-wide apexd/checkpoint decision and immediately before that root's Package install.
    pub fn prepare_resume(
        &self,
        token: &StagedResumeToken,
        sessions: &SessionSetWork,
    ) -> Result<(), StagedSessionFailure> {
        self.ensure_generation(
            token.session_id,
            token.generation,
            GenerationPhase::Resuming,
        )
        .map_err(|message| failure(token.session_id, INSTALL_FAILED_INTERNAL_ERROR, message))?;
        let facts = validate_staged_session_set(sessions)
            .map_err(|message| failure(token.session_id, INSTALL_ACTIVATION_FAILED, message))?;
        if facts.session_id != token.session_id || facts.contains_apex != token.contains_apex {
            return Err(failure(
                token.session_id,
                INSTALL_FAILED_INTERNAL_ERROR,
                "staged resume token disagrees with the recovered root".to_owned(),
            ));
        }
        if token.contains_apex {
            self.prepare_activated_apex_data(sessions, &facts)
                .map_err(|message| failure(token.session_id, INSTALL_ACTIVATION_FAILED, message))?;
        }
        Ok(())
    }

    /// Called after the real PackageInstallSessionAuthority has durably installed every APK leaf
    /// and immediately before the adapter reports `Applied` to PackageInstaller. API 34 mutates
    /// the PackageInstaller session in the completion continuation and schedules its settings
    /// write; StagingManager must not become the owner of that mutation or persistence.
    pub fn finish_resume(
        &self,
        token: StagedResumeToken,
        package_install_applied_is_durable: bool,
    ) -> Result<(), StagedSessionFailure> {
        self.ensure_generation(
            token.session_id,
            token.generation,
            GenerationPhase::Resuming,
        )
        .map_err(|message| failure(token.session_id, INSTALL_FAILED_INTERNAL_ERROR, message))?;
        if !package_install_applied_is_durable {
            let message = "Package did not durably apply the staged APK set".to_owned();
            let result = self.handle_installation_failure(
                token.session_id,
                token.contains_apex,
                &message,
                token.checkpoint,
            );
            self.remove_generation(token.session_id, token.generation);
            return Err(failure(
                token.session_id,
                INSTALL_FAILED_INTERNAL_ERROR,
                result.err().unwrap_or(message),
            ));
        }
        self.remove_generation(token.session_id, token.generation);
        if token.contains_apex {
            if token.checkpoint.supported {
                self.state()
                    .successful_staged_session_ids
                    .push(token.session_id);
            } else if let Err(error) = self.apex.mark_staged_session_successful(token.session_id) {
                // API 34 logs this and lets apexd recover; an applied install is not rolled back.
                log::error!(
                    "Failed to mark apexd session {} successful: {error}",
                    token.session_id
                );
            }
        }
        Ok(())
    }

    pub fn fail_resume(
        &self,
        token: StagedResumeToken,
        error_code: i32,
        message: &str,
    ) -> StagedSessionFailure {
        let session_id = token.session_id;
        match self.fail_resume_with_terminal_action(token, error_code, message) {
            Ok(result) => result.failure,
            Err(error) => {
                log::error!("{error}");
                failure(session_id, INSTALL_FAILED_INTERNAL_ERROR, error)
            }
        }
    }

    pub fn fail_resume_with_terminal_action(
        &self,
        token: StagedResumeToken,
        error_code: i32,
        message: &str,
    ) -> Result<StagedResumeFailureResult, String> {
        if let Err(error) = self.ensure_generation(
            token.session_id,
            token.generation,
            GenerationPhase::Resuming,
        ) {
            return Ok(StagedResumeFailureResult {
                failure: failure(token.session_id, INSTALL_FAILED_INTERNAL_ERROR, error),
                terminal_action: StagingManagerTerminalAction::None,
            });
        }
        self.remove_generation(token.session_id, token.generation);
        let terminal_action = self.handle_installation_failure(
            token.session_id,
            token.contains_apex,
            message,
            token.checkpoint,
        )?;
        Ok(StagedResumeFailureResult {
            failure: failure(token.session_id, error_code, message.to_owned()),
            terminal_action,
        })
    }

    /// Drops only a transient resume generation after an earlier root issued a batch-wide abort
    /// or reboot. PackageInstaller remains the session authority and receives an unchanged result.
    pub fn discard_resume_after_terminal_action(
        &self,
        token: StagedResumeToken,
    ) -> Result<(), String> {
        self.ensure_generation(
            token.session_id,
            token.generation,
            GenerationPhase::Resuming,
        )?;
        self.remove_generation(token.session_id, token.generation);
        Ok(())
    }

    /// Synchronous committed-session abandon barrier called before Storage removes the stage.
    pub fn abort_committed_session(&self, sessions: &SessionSetWork) -> Result<(), String> {
        let facts = validate_staged_session_set(sessions)?;
        self.ensure_ready()?;
        if facts.contains_apex {
            match self.apex.session(facts.session_id)? {
                Some(status) if !status.state.finalized() => {
                    if let Err(error) = self.apex.abort_staged_session(facts.session_id) {
                        // API 34 logs and still permits stage cleanup, which prevents activation.
                        log::error!(
                            "Failed to abort active apexd session {}: {error}",
                            facts.session_id
                        );
                    }
                }
                _ => {}
            }
        }
        self.remove_any_generation(facts.session_id);
        Ok(())
    }

    /// Frozen PackageInstaller's committed-abort effect carries only the root ID and Storage
    /// leases. Querying apexd live is equivalent to API 34's `containsApexSession` fast-path plus
    /// `getStagedSessionInfo`: an absent apexd session is an APK-only/no-active-APEX success.
    pub fn abort_committed_session_by_id(&self, session_id: i32) -> Result<(), String> {
        if session_id <= 0 {
            return Err("invalid committed staged session ID".to_owned());
        }
        self.ensure_ready()?;
        match self.apex.session(session_id)? {
            Some(status) if !status.state.finalized() => {
                if let Err(error) = self.apex.abort_staged_session(session_id) {
                    log::error!("Failed to abort active apexd session {session_id}: {error}");
                }
            }
            _ => {}
        }
        self.remove_any_generation(session_id);
        Ok(())
    }

    /// Produces PackageInstaller completion facts only for APEX leaves already applied by apexd.
    /// Package remains the live UID authority; no package/session fact is retained here.
    pub fn applied_apex_install_completion(
        &self,
        sessions: &SessionSetWork,
    ) -> Result<Vec<InstalledSession>, String> {
        validate_staged_session_set(sessions)?;
        let endpoints = self.operation_endpoints()?;
        let mut installed = Vec::new();
        for session in apex_leaves(sessions) {
            let package_name = session.package_name.as_deref().ok_or_else(|| {
                format!("APEX session {} has no package name", session.session_id)
            })?;
            let identity = endpoints
                .package
                .package_data_identity(package_name, &[session.user_id])?
                .ok_or_else(|| {
                    format!(
                        "Package has no applied APEX identity for session {} package {package_name}",
                        session.session_id
                    )
                })?;
            if !identity.installed_user_ids.contains(&session.user_id)
                || session.user_id < 0
                || !(0..100_000).contains(&identity.app_id)
            {
                return Err(format!(
                    "Package returned invalid applied APEX identity for session {}",
                    session.session_id
                ));
            }
            let package_uid = session
                .user_id
                .checked_mul(100_000)
                .and_then(|base| base.checked_add(identity.app_id))
                .ok_or_else(|| format!("APEX UID overflow for session {}", session.session_id))?;
            installed.push(InstalledSession {
                session_id: session.session_id,
                package_name: Some(package_name.to_owned()),
                package_uid,
                // At this post-reboot point Package's live snapshot already contains the active
                // APEX. API 34 treats its null InstallingSession result as the applied update.
                replacing: true,
            });
        }
        Ok(installed)
    }

    /// PHASE_BOOT_COMPLETED: mark checkpointed APEX sessions successful, then notify apexd that
    /// boot completed. This lifecycle has no Package, Rollback, vold, or Power readiness edge.
    /// Individual apexd failures are diagnostic-only, as in API 34's `ApexManager` wrappers.
    pub fn on_boot_completed(&self) -> Result<(), String> {
        self.check_live()?;
        let session_ids = {
            let mut state = self.state();
            match state.boot_completion {
                BootCompletionPhase::Complete => return Ok(()),
                BootCompletionPhase::InProgress => {
                    return Err("StagingManager boot completion is already in progress".to_owned())
                }
                BootCompletionPhase::Pending => {
                    state.boot_completion = BootCompletionPhase::InProgress;
                }
            }
            state.successful_staged_session_ids.clone()
        };

        if let Err(error) = self.apex.ensure_ready() {
            let mut state = self.state();
            if state.boot_completion == BootCompletionPhase::InProgress {
                state.boot_completion = BootCompletionPhase::Pending;
            }
            return Err(error);
        }

        for session_id in session_ids {
            if let Err(error) = self.apex.mark_staged_session_successful(session_id) {
                log::error!("Failed to mark apexd session {session_id} successful: {error}");
            }
        }
        if let Err(error) = self.apex.mark_boot_completed() {
            // ApexManager logs RemoteException here and lets the boot phase continue. The thin
            // endpoint reacquires apexservice on every call, so system_server restart naturally
            // reaches the restarted authority without retaining a dead Binder.
            log::error!("Failed to notify apexd that boot completed: {error}");
        }
        self.state().boot_completion = BootCompletionPhase::Complete;
        Ok(())
    }

    /// ACTION_BOOT_COMPLETED: release deferred verification and log apexd revert facts. The caller
    /// owns scheduling the returned session IDs on PackageInstaller's existing Handler.
    pub fn on_boot_completed_broadcast(
        &self,
        reverify_session_ids: Vec<i32>,
    ) -> Result<Vec<i32>, String> {
        self.check_live()?;
        let mut seen = BTreeSet::new();
        if reverify_session_ids
            .iter()
            .any(|session_id| *session_id <= 0 || !seen.insert(*session_id))
        {
            return Err("invalid deferred staged-session verification list".to_owned());
        }
        let (failed_packages, native_reason) = {
            let mut state = self.state();
            (
                std::mem::take(&mut state.failed_package_names),
                std::mem::take(&mut state.native_failure_reason),
            )
        };
        if !failed_packages.is_empty() {
            self.operation_endpoints()?
                .diagnostics
                .log_apex_revert(&failed_packages, &native_reason);
        }
        // IDs are round-tripped from restore_sessions rather than retained here, so
        // PackageInstaller remains the only session authority.
        Ok(reverify_session_ids)
    }

    pub fn system_ready(&self) -> Result<(), String> {
        self.check_live()?;
        // `File.delete()` is unchecked here in API 34. A stale diagnostic file can influence a
        // later revert message, but deletion failure is not recovery state and is not reported.
        let _ = fs::remove_file(&self.failure_reason_file);
        Ok(())
    }

    pub fn shutdown(&self) {
        let mut state = self.state();
        state.shutdown = true;
        state.generations.clear();
        state.successful_staged_session_ids.clear();
    }

    fn prepare_activated_apex_data(
        &self,
        sessions: &SessionSetWork,
        facts: &SessionFacts,
    ) -> Result<(), String> {
        let endpoints = self.operation_endpoints()?;
        let apex_sessions = apex_leaves(sessions);
        let mut package_names = BTreeSet::new();
        for apex in &apex_sessions {
            let package_name = apex
                .package_name
                .as_deref()
                .ok_or_else(|| format!("APEX session {} has no package name", apex.session_id))?;
            if let Some(error) = endpoints.package.apk_in_apex_install_error(package_name)? {
                return Err(format!(
                    "Failed to install apk-in-apex of {package_name}: {error}"
                ));
            }
            for apk in endpoints.package.apks_in_apex(package_name)? {
                if !package_names.insert(apk.clone()) {
                    return Err(format!(
                        "APEX session {} has duplicate apk-in-apex {apk}",
                        apex.session_id
                    ));
                }
            }
        }
        if sessions.sessions.len() > 1 {
            for apk in apk_leaves(sessions) {
                if let Some(name) = apk.package_name.as_ref() {
                    if !package_names.insert(name.clone()) {
                        return Err(format!(
                            "APK+APEX atomic session {} repeats package {name}",
                            facts.session_id
                        ));
                    }
                }
            }
        }
        if !facts.enable_rollback && !facts.is_rollback {
            return Ok(());
        }

        let all_users = endpoints.package.all_user_ids()?;
        for apex in apex_sessions {
            let apex_name = apex
                .package_name
                .as_deref()
                .ok_or_else(|| format!("APEX session {} has no package name", apex.session_id))?;
            endpoints
                .rollback
                .snapshot_and_restore_user_data(RollbackDataRequest {
                    package_name: apex_name.to_owned(),
                    user_ids: all_users.clone(),
                    app_id: 0,
                    ce_data_inode: 0,
                    se_info: None,
                    token: 0,
                })?;
            for apk_name in endpoints.package.apks_in_apex(apex_name)? {
                let identity = match endpoints
                    .package
                    .package_data_identity(&apk_name, &all_users)?
                {
                    Some(identity) => identity,
                    None => {
                        // API 34 reports this and continues with the remaining APKs-in-APEX.
                        log::error!("Could not find package {apk_name} for rollback userdata");
                        continue;
                    }
                };
                endpoints
                    .rollback
                    .snapshot_and_restore_user_data(RollbackDataRequest {
                        package_name: identity.package_name,
                        user_ids: identity.installed_user_ids,
                        app_id: identity.app_id,
                        ce_data_inode: identity.ce_data_inode,
                        se_info: Some(identity.se_info),
                        token: 0,
                    })?;
            }
        }
        Ok(())
    }

    fn handle_installation_failure(
        &self,
        session_id: i32,
        contains_apex: bool,
        message: &str,
        checkpoint: CheckpointStatus,
    ) -> Result<StagingManagerTerminalAction, String> {
        let reason = format!("Failed to install sessionId: {session_id} Error: {message}");
        let checkpoint_action = self.abort_checkpoint(&reason, checkpoint)?;
        if !contains_apex {
            return Ok(checkpoint_action);
        }
        match self.apex.revert_active_sessions() {
            Ok(()) => {
                self.operation_endpoints()?.power.reboot(None)?;
                Ok(StagingManagerTerminalAction::RebootRequested)
            }
            Err(error) => {
                log::error!(
                    "Failed to revert active apexd sessions after session {session_id}: {error}"
                );
                Ok(checkpoint_action)
            }
        }
    }

    fn abort_checkpoint(
        &self,
        reason: &str,
        checkpoint: CheckpointStatus,
    ) -> Result<StagingManagerTerminalAction, String> {
        log::error!("{reason}");
        if !checkpoint.supported || !checkpoint.needed {
            return Ok(StagingManagerTerminalAction::None);
        }
        if let Err(error) = write_failure_reason(&self.failure_reason_file, reason) {
            log::warn!("Failed to save staged-install failure reason: {error}");
        }
        if let Err(error) = self.apex.revert_active_sessions() {
            log::error!("Failed to revert active apexd sessions: {error}");
        }
        if let Err(error) = self.checkpoint.abort("abort-staged-install", false) {
            // A vold failure means rollback cannot be proven. AOSP reverts apexd again and
            // requests a direct reboot rather than continuing in a falsely-ready boot.
            self.operation_endpoints()?
                .diagnostics
                .wtf(&format!("Failed to abort filesystem checkpoint: {error}"));
            if let Err(revert_error) = self.apex.revert_active_sessions() {
                log::error!(
                    "Failed to revert apexd after checkpoint abort failure: {revert_error}"
                );
            }
            self.operation_endpoints()?.power.reboot(None)?;
            return Ok(StagingManagerTerminalAction::RebootRequested);
        }
        Ok(StagingManagerTerminalAction::AbortRequested)
    }

    fn abort_submitted_apex(&self, session_id: i32, contains_apex: bool) {
        if !contains_apex {
            return;
        }
        if let Err(error) = self.apex.abort_staged_session(session_id) {
            log::error!("Failed to abort submitted apexd session {session_id}: {error}");
        }
    }

    fn record_apex_revert_failure(&self, sessions: &SessionSetWork, status: &ApexSessionStatus) {
        if status.crashing_native_process.is_empty() {
            return;
        }
        let mut state = self.state();
        state.native_failure_reason = status.crashing_native_process.clone();
        for apex in apex_leaves(sessions) {
            if let Some(package_name) = apex.package_name.as_ref() {
                state.failed_package_names.push(package_name.clone());
            }
        }
    }

    fn reason_for_revert(&self, native_failure_reason: &str) -> String {
        if let Some(reason) = self
            .boot_failure_reason
            .as_ref()
            .filter(|reason| !reason.is_empty())
        {
            return reason.clone();
        }
        if !native_failure_reason.is_empty() {
            return format!(
                "Session reverted due to crashing native process: {native_failure_reason}"
            );
        }
        let state = self.state();
        if !state.native_failure_reason.is_empty() {
            return format!(
                "Session reverted due to crashing native process: {}",
                state.native_failure_reason
            );
        }
        String::new()
    }

    fn insert_generation(
        &self,
        session_id: i32,
        _contains_apex: bool,
        _checkpoint: CheckpointStatus,
    ) -> Result<u64, String> {
        let mut state = self.state();
        if state.shutdown {
            return Err("StagingManager shutdown has begun".to_owned());
        }
        state.next_generation = state
            .next_generation
            .checked_add(1)
            .ok_or_else(|| "StagingManager generation exhausted".to_owned())?;
        let generation = state.next_generation;
        state.generations.insert(
            session_id,
            GenerationState {
                generation,
                phase: GenerationPhase::Submitted,
            },
        );
        Ok(generation)
    }

    fn ensure_generation(
        &self,
        session_id: i32,
        generation: u64,
        phase: GenerationPhase,
    ) -> Result<(), String> {
        let state = self.state();
        let current = state
            .generations
            .get(&session_id)
            .ok_or_else(|| format!("stale staged session {session_id} completion"))?;
        if current.generation != generation || current.phase != phase {
            return Err(format!(
                "stale staged session {session_id} generation {generation}"
            ));
        }
        Ok(())
    }

    fn set_phase(
        &self,
        session_id: i32,
        generation: u64,
        phase: GenerationPhase,
    ) -> Result<(), String> {
        let mut state = self.state();
        let current = state
            .generations
            .get_mut(&session_id)
            .ok_or_else(|| format!("stale staged session {session_id} completion"))?;
        if current.generation != generation {
            return Err(format!(
                "stale staged session {session_id} generation {generation}"
            ));
        }
        current.phase = phase;
        Ok(())
    }

    fn remove_generation(&self, session_id: i32, generation: u64) {
        let mut state = self.state();
        if state
            .generations
            .get(&session_id)
            .map_or(false, |current| current.generation == generation)
        {
            state.generations.remove(&session_id);
        }
    }

    fn remove_any_generation(&self, session_id: i32) {
        self.state().generations.remove(&session_id);
    }

    fn check_live(&self) -> Result<(), String> {
        if self.state().shutdown {
            Err("StagingManager shutdown has begun".to_owned())
        } else {
            Ok(())
        }
    }

    fn state(&self) -> MutexGuard<'_, RuntimeState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

struct SessionFacts {
    session_id: i32,
    contains_apex: bool,
    enable_rollback: bool,
    is_rollback: bool,
    apex_child_session_ids: Vec<i32>,
}

fn validate_staged_session_set(sessions: &SessionSetWork) -> Result<SessionFacts, String> {
    let root = sessions
        .sessions
        .first()
        .ok_or_else(|| "empty staged session set".to_owned())?;
    if root.session_id != sessions.root_session_id || root.parent_session_id != INVALID_SESSION_ID {
        return Err("staged session snapshot does not start with its root".to_owned());
    }
    if !root.params.staged || !root.committed || !root.sealed || root.session_failed {
        return Err(format!(
            "session {} is not a committed staged generation",
            root.session_id
        ));
    }
    if root.params.multiPackage != !root.child_session_ids.is_empty()
        || sessions.sessions.len() != root.child_session_ids.len() + 1
    {
        return Err(format!(
            "session {} has an invalid child graph",
            root.session_id
        ));
    }
    let mut seen = BTreeSet::new();
    let mut contains_apex = false;
    let mut apex_child_session_ids = Vec::new();
    for (index, session) in sessions.sessions.iter().enumerate() {
        if !seen.insert(session.session_id)
            || !session.params.staged
            || session.user_id != root.user_id
            || session.session_failed
            || session.session_applied
        {
            return Err(format!(
                "session {} changed the staged atomic generation",
                session.session_id
            ));
        }
        if index > 0
            && (session.parent_session_id != root.session_id
                || root.child_session_ids[index - 1] != session.session_id
                || session.params.multiPackage)
        {
            return Err(format!(
                "child session {} disagrees with staged root {}",
                session.session_id, root.session_id
            ));
        }
        if session.params.installFlags & INSTALL_APEX != 0 {
            contains_apex = true;
            if index > 0 {
                apex_child_session_ids.push(session.session_id);
            }
        }
    }
    Ok(SessionFacts {
        session_id: root.session_id,
        contains_apex,
        enable_rollback: root.params.installFlags & INSTALL_ENABLE_ROLLBACK != 0,
        is_rollback: root.params.installReason == INSTALL_REASON_ROLLBACK,
        apex_child_session_ids,
    })
}

fn apex_leaves(sessions: &SessionSetWork) -> Vec<&SessionInstallWork> {
    sessions
        .sessions
        .iter()
        .filter(|session| {
            !session.params.multiPackage && session.params.installFlags & INSTALL_APEX != 0
        })
        .collect()
}

fn apk_leaves(sessions: &SessionSetWork) -> Vec<&SessionInstallWork> {
    sessions
        .sessions
        .iter()
        .filter(|session| {
            !session.params.multiPackage && session.params.installFlags & INSTALL_APEX == 0
        })
        .collect()
}

fn failure(session_id: i32, error_code: i32, message: String) -> StagedSessionFailure {
    StagedSessionFailure {
        session_id,
        error_code,
        message,
    }
}

fn read_failure_reason(path: &Path) -> Result<Option<String>, String> {
    let mut input = match fs::File::open(path) {
        Ok(input) => input,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("open staged-install failure reason: {error}")),
    };
    let mut contents = String::new();
    input
        .read_to_string(&mut contents)
        .map_err(|error| format!("read staged-install failure reason: {error}"))?;
    Ok(contents.lines().next().map(str::to_owned))
}

fn write_failure_reason(path: &Path, reason: &str) -> Result<(), String> {
    let mut output = fs::File::create(path)
        .map_err(|error| format!("create staged-install failure reason: {error}"))?;
    output
        .write_all(reason.as_bytes())
        .map_err(|error| format!("write staged-install failure reason: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallSessionParams::NativeInstallSessionParams;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[derive(Default)]
    struct Calls {
        submitted: AtomicUsize,
        marked_ready: AtomicUsize,
        aborted_apex: AtomicUsize,
        reverted: AtomicUsize,
        checkpoint_started: AtomicUsize,
        checkpoint_aborted: AtomicUsize,
        snapshot: AtomicUsize,
        ready: AtomicBool,
        checkpoint_ready: AtomicUsize,
        package_ready: AtomicUsize,
        rollback_ready: AtomicUsize,
        power_ready: AtomicUsize,
        apex_lifecycle: Mutex<Vec<String>>,
        mark_success_results: Mutex<VecDeque<Result<(), String>>>,
        mark_boot_results: Mutex<VecDeque<Result<(), String>>>,
        diagnostics: Mutex<Vec<String>>,
    }

    struct FakeApex(Arc<Calls>);
    impl StagingManagerApexEndpoint for FakeApex {
        fn ensure_ready(&self) -> Result<(), String> {
            self.0
                .apex_lifecycle
                .lock()
                .unwrap()
                .push("ensure-ready".to_owned());
            if self.0.ready.load(Ordering::SeqCst) {
                Ok(())
            } else {
                Err("apexd missing".into())
            }
        }
        fn submit_staged_session(&self, _: &ApexSubmission) -> Result<(), String> {
            self.0.submitted.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn mark_staged_session_ready(&self, _: i32) -> Result<(), String> {
            self.0.marked_ready.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn session(&self, id: i32) -> Result<Option<ApexSessionStatus>, String> {
            Ok(Some(ApexSessionStatus {
                session_id: id,
                state: ApexSessionState::Activated,
                error_message: String::new(),
                crashing_native_process: String::new(),
            }))
        }
        fn sessions(&self) -> Result<Vec<ApexSessionStatus>, String> {
            Ok(Vec::new())
        }
        fn abort_staged_session(&self, _: i32) -> Result<(), String> {
            self.0.aborted_apex.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn revert_active_sessions(&self) -> Result<(), String> {
            self.0.reverted.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn mark_staged_session_successful(&self, session_id: i32) -> Result<(), String> {
            self.0
                .apex_lifecycle
                .lock()
                .unwrap()
                .push(format!("mark-success:{session_id}"));
            self.0
                .mark_success_results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(()))
        }
        fn mark_boot_completed(&self) -> Result<(), String> {
            self.0
                .apex_lifecycle
                .lock()
                .unwrap()
                .push("mark-boot-completed".to_owned());
            self.0
                .mark_boot_results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(()))
        }
    }

    struct FakeCheckpoint(Arc<Calls>);
    impl StagingManagerCheckpointEndpoint for FakeCheckpoint {
        fn ensure_ready(&self) -> Result<(), String> {
            self.0.checkpoint_ready.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn status(&self) -> Result<CheckpointStatus, String> {
            Ok(CheckpointStatus {
                supported: true,
                needed: true,
            })
        }
        fn start(&self, tries: i32) -> Result<(), String> {
            assert_eq!(tries, 2);
            self.0.checkpoint_started.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn commit(&self) -> Result<(), String> {
            Ok(())
        }
        fn abort(&self, reason: &str, retry: bool) -> Result<(), String> {
            assert_eq!(reason, "abort-staged-install");
            assert!(!retry);
            self.0.checkpoint_aborted.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    struct FakePackage(Arc<Calls>);
    impl StagingManagerPackageEndpoint for FakePackage {
        fn ensure_ready(&self) -> Result<(), String> {
            self.0.package_ready.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn all_user_ids(&self) -> Result<Vec<i32>, String> {
            Ok(vec![0])
        }
        fn apk_in_apex_install_error(&self, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn apks_in_apex(&self, _: &str) -> Result<Vec<String>, String> {
            Ok(Vec::new())
        }
        fn package_data_identity(
            &self,
            _: &str,
            _: &[i32],
        ) -> Result<Option<PackageDataIdentity>, String> {
            Ok(None)
        }
    }

    struct FakeRollback(Arc<Calls>);
    impl StagingManagerRollbackEndpoint for FakeRollback {
        fn ensure_ready(&self) -> Result<(), String> {
            self.0.rollback_ready.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn notify_staged_session(&self, _: i32) -> Result<i32, String> {
            Ok(91)
        }
        fn rollback_id_for_commit_session(&self, _: i32) -> Result<i32, String> {
            Ok(91)
        }
        fn snapshot_and_restore_user_data(&self, _: RollbackDataRequest) -> Result<(), String> {
            self.0.snapshot.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    struct FakePower(Arc<Calls>);
    impl StagingManagerPowerEndpoint for FakePower {
        fn ensure_ready(&self) -> Result<(), String> {
            self.0.power_ready.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn reboot(&self, _: Option<&str>) -> Result<(), String> {
            Ok(())
        }
    }
    struct FakeDiagnostics(Arc<Calls>);
    impl StagingManagerDiagnostics for FakeDiagnostics {
        fn wtf(&self, message: &str) {
            self.0.diagnostics.lock().unwrap().push(message.to_owned());
        }
        fn log_apex_revert(&self, _: &[String], _: &str) {}
    }

    fn manager(calls: Arc<Calls>) -> Arc<NativeStagingManager> {
        calls.ready.store(true, Ordering::SeqCst);
        let root =
            std::env::temp_dir().join(format!("native-staging-manager-{}", std::process::id()));
        NativeStagingManager::new(NativeStagingManagerDependencies {
            android_root: root,
            apex: Arc::new(FakeApex(calls.clone())),
            checkpoint: Arc::new(FakeCheckpoint(calls.clone())),
            package: Arc::new(FakePackage(calls.clone())),
            rollback: Arc::new(FakeRollback(calls.clone())),
            power: Arc::new(FakePower(calls.clone())),
            diagnostics: Arc::new(FakeDiagnostics(calls)),
        })
        .unwrap()
    }

    fn apex_session() -> SessionSetWork {
        SessionSetWork {
            root_session_id: 41,
            sessions: vec![SessionInstallWork {
                session_id: 41,
                user_id: 0,
                original_installer_uid: 1000,
                original_installer_package: "android".into(),
                installer_uid: 1000,
                installer_package: Some("android".into()),
                installer_package_uid: 1000,
                installer_attribution_tag: None,
                initiating_package: None,
                originating_package: None,
                update_owner_package: None,
                params: NativeInstallSessionParams {
                    staged: true,
                    installFlags: INSTALL_APEX | INSTALL_ENABLE_ROLLBACK,
                    installReason: 0,
                    multiPackage: false,
                    ..Default::default()
                },
                stage: None,
                parent_session_id: -1,
                child_session_ids: Vec::new(),
                created_millis: 1,
                committed_millis: 2,
                committed: true,
                sealed: true,
                session_ready: false,
                session_applied: false,
                session_failed: false,
                session_error_code: 0,
                session_error_message: String::new(),
                permissions_accepted: true,
                package_name: Some("com.android.apex.test".into()),
                version_code: 2,
                files: Vec::new(),
                checksums: BTreeMap::new(),
                has_app_metadata: false,
                data_loader_finished: true,
            }],
        }
    }

    #[test]
    fn ready_is_durable_before_apexd_ready_and_stale_completion_is_rejected() {
        let calls = Arc::new(Calls::default());
        let manager = manager(calls.clone());
        let token = manager
            .begin_pre_reboot_verification(&apex_session())
            .unwrap();
        assert_eq!(calls.submitted.load(Ordering::SeqCst), 1);
        assert_eq!(calls.checkpoint_started.load(Ordering::SeqCst), 1);
        assert_eq!(calls.marked_ready.load(Ordering::SeqCst), 0);
        manager
            .finish_pre_reboot_verification(token.clone(), true)
            .unwrap();
        assert_eq!(calls.marked_ready.load(Ordering::SeqCst), 1);
        assert!(manager.finish_pre_reboot_verification(token, true).is_err());
    }

    #[test]
    fn missing_external_owner_fails_before_first_mutation() {
        let calls = Arc::new(Calls::default());
        let manager = manager(calls.clone());
        calls.ready.store(false, Ordering::SeqCst);
        assert!(manager
            .begin_pre_reboot_verification(&apex_session())
            .is_err());
        assert_eq!(calls.submitted.load(Ordering::SeqCst), 0);
        assert_eq!(calls.checkpoint_started.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn boot_lifecycle_uses_only_apex_and_preserves_committed_session_order_once() {
        let calls = Arc::new(Calls::default());
        let manager = manager(calls.clone());
        manager
            .state()
            .successful_staged_session_ids
            .extend([52, 41]);

        manager.on_boot_completed().unwrap();
        manager.on_boot_completed().unwrap();

        assert_eq!(
            calls.apex_lifecycle.lock().unwrap().as_slice(),
            [
                "ensure-ready",
                "mark-success:52",
                "mark-success:41",
                "mark-boot-completed"
            ]
        );
        assert_eq!(calls.checkpoint_ready.load(Ordering::SeqCst), 0);
        assert_eq!(calls.package_ready.load(Ordering::SeqCst), 0);
        assert_eq!(calls.rollback_ready.load(Ordering::SeqCst), 0);
        assert_eq!(calls.power_ready.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn boot_lifecycle_keeps_api34_order_after_individual_apex_failures() {
        let calls = Arc::new(Calls::default());
        calls
            .mark_success_results
            .lock()
            .unwrap()
            .push_back(Err("session failure".to_owned()));
        calls
            .mark_boot_results
            .lock()
            .unwrap()
            .push_back(Err("boot notification failure".to_owned()));
        let manager = manager(calls.clone());
        manager.state().successful_staged_session_ids.push(41);

        manager.on_boot_completed().unwrap();

        assert_eq!(
            calls.apex_lifecycle.lock().unwrap().as_slice(),
            ["ensure-ready", "mark-success:41", "mark-boot-completed"]
        );
    }

    #[test]
    fn apex_readiness_failure_does_not_latch_false_boot_completion() {
        let calls = Arc::new(Calls::default());
        let manager = manager(calls.clone());
        manager.state().successful_staged_session_ids.push(41);
        calls.ready.store(false, Ordering::SeqCst);

        assert_eq!(manager.on_boot_completed().unwrap_err(), "apexd missing");
        assert_eq!(
            manager.state().boot_completion,
            BootCompletionPhase::Pending
        );
        calls.ready.store(true, Ordering::SeqCst);
        manager.on_boot_completed().unwrap();

        assert_eq!(
            calls.apex_lifecycle.lock().unwrap().as_slice(),
            [
                "ensure-ready",
                "ensure-ready",
                "mark-success:41",
                "mark-boot-completed"
            ]
        );
    }
}
