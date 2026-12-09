// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/backup/BackupAgent.java
// Copyright (C) 2009 The Android Open Source Project

//! Application-process side of the Native Backup-agent boundary.
//!
//! AMS schedules create/destroy onto ActivityThread's existing unquittable main Handler.  The
//! returned agent endpoint executes backup and restore calls on the incoming Binder thread,
//! matching `BackupAgent.BackupServiceBinder`; no adapter thread or executor is created.

use binder::ParcelFileDescriptor;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use crate::native_backup_agent_framework::model::{AgentBackupDestination, AgentBindSpec, AgentOperationMode, ANDROID_USER_RANGE};

const BACKUP_AGENT_RESULT_SUCCESS: i64 = 0;
const BACKUP_AGENT_RESULT_ERROR: i64 = -1;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Duplicates an AIDL-borrowed descriptor before converting it to an owned app-host call.
///
/// This is mandatory even for a local Binder optimization: API 34's system-process restore
/// runners explicitly dup because local Binder does not provide the remote transaction's FD copy.
pub fn duplicate_backup_agent_descriptor(
    descriptor: &ParcelFileDescriptor,
) -> Result<ParcelFileDescriptor, String> {
    descriptor
        .as_ref()
        .try_clone()
        .map(ParcelFileDescriptor::new)
        .map_err(|error| format!("duplicate Backup agent descriptor: {error}"))
}

/// Immutable specialization/bind facts for this Native application process.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupAgentProcessIdentity {
    /// Original application process name.
    pub process_name: String,
    /// UID of the attached application process.
    pub uid: u32,
    /// User whose application process hosts this agent.
    pub instantiated_user_id: i32,
    /// Packages actually loaded into this application process.
    pub package_names: BTreeSet<String>,
    /// Original process isolation classification.
    pub isolated: bool,
    /// Original SDK-sandbox process classification.
    pub sdk_sandbox: bool,
    /// Whether `bindApplication` created the base Application and omitted providers for a newly
    /// launched full-restore process. A reused normal process legitimately remains false.
    pub restricted_backup_mode: bool,
}

impl BackupAgentProcessIdentity {
    fn validate_create(&self, spec: &AgentBindSpec) -> Result<(), String> {
        spec.validate()?;
        if self.isolated || self.sdk_sandbox {
            return Err("isolated/SDK-sandbox process cannot host a Backup agent".to_owned());
        }
        if self.uid != spec.package.package_uid {
            return Err(format!(
                "Backup agent package UID {} does not match process UID {}",
                spec.package.package_uid, self.uid
            ));
        }
        if self.process_name != spec.package.process_name {
            return Err(format!(
                "Backup agent process {} does not match attached process {}",
                spec.package.process_name, self.process_name
            ));
        }
        if self.instantiated_user_id != spec.package.instantiated_user_id {
            return Err(format!(
                "Backup agent instantiated user {} does not match process user {}",
                spec.package.instantiated_user_id, self.instantiated_user_id
            ));
        }
        if !self.package_names.contains(&spec.package.package_name) {
            return Err(format!(
                "Backup package {} is not loaded into process {}",
                spec.package.package_name, self.process_name
            ));
        }
        let uid_user = i32::try_from(self.uid / ANDROID_USER_RANGE)
            .map_err(|_| "Backup process UID user exceeds Android int".to_owned())?;
        if !spec.package.platform_or_system_ui_singleton && uid_user != self.instantiated_user_id {
            return Err("Backup process UID and instantiated user do not match".to_owned());
        }
        Ok(())
    }
}

/// Context attached to one app-owned Native backup agent before `on_create`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupAgentCreationContext {
    /// Package whose application agent is being invoked.
    pub package_name: String,
    /// Original application process name.
    pub process_name: String,
    /// Package-owned UID supplied at the bind boundary.
    pub package_uid: u32,
    /// User whose backup operation this call targets.
    pub target_user_id: i32,
    /// User whose application process hosts this agent.
    pub instantiated_user_id: i32,
    /// Original backup or restore operation mode.
    pub mode: AgentOperationMode,
    /// Original backup destination.
    pub destination: AgentBackupDestination,
    /// Restricted backup mode established by bindApplication.
    pub restricted_backup_mode: bool,
}

/// Required API-34 `BackupAgent.onRestoreFile` inputs after Binder carrier validation.
///
/// Operation token/generation and the package/user identity remain owned by `AgentEntry`: they
/// select and complete the exact Backup operation, but are not application-agent arguments.
pub struct NativeApplicationRestoreFileInput<'a> {
    /// Transferred or borrowed backup data descriptor.
    pub data: &'a ParcelFileDescriptor,
    /// Restore-file byte count.
    pub size: u64,
    /// Original restore-file type.
    pub file_type: i32,
    /// Original backup storage domain.
    pub domain: &'a str,
    /// Original domain-relative restore path.
    pub path: &'a str,
    /// Original restore-file Unix mode bits.
    pub mode: u64,
    /// Original restore-file modification time in seconds.
    pub modified_time_seconds: u64,
}

/// Owner-specific API-34 full-backup measurement output.
///
/// `BackupAgent.doMeasureFullBackup()` reports this accumulated value from its finally block,
/// including when application code fails.  The app implementation therefore records every byte
/// through this carrier instead of returning a synthetic success value.
#[derive(Debug)]
pub struct NativeApplicationFullBackupMeasureOutput {
    quota_bytes: i64,
    transport_flags: i32,
    size_bytes: i64,
}

/// Owner-specific representation of API-34 `FullBackupDataOutput`.
///
/// Both `doFullBackup()` and `doMeasureFullBackup()` invoke the same application
/// `onFullBackup()` implementation.  The variant is therefore an output mode, not a distinct
/// app callback: stream mode exposes the transferred pipe, while measure mode accumulates the
/// size reported through the same callback's finally path.
pub enum NativeApplicationFullBackupOutput<'a> {
    /// Original full-backup pipe output.
    Stream {
        /// Borrowed full-backup pipe descriptor.
        data: &'a ParcelFileDescriptor,
        /// Transport-selected quota in bytes.
        quota_bytes: i64,
        /// Original transport capability flags.
        transport_flags: i32,
    },
    /// Original full-backup counting output.
    Measure(NativeApplicationFullBackupMeasureOutput),
}

impl<'a> NativeApplicationFullBackupOutput<'a> {
    /// Constructs the original full-backup pipe output with its quota and flags.
    pub fn stream(data: &'a ParcelFileDescriptor, quota_bytes: i64, transport_flags: i32) -> Self {
        Self::Stream {
            data,
            quota_bytes,
            transport_flags,
        }
    }

    /// Constructs the original counting output with its quota and flags.
    pub fn measure(quota_bytes: i64, transport_flags: i32) -> Self {
        Self::Measure(NativeApplicationFullBackupMeasureOutput::new(
            quota_bytes,
            transport_flags,
        ))
    }

    /// Transport-selected quota in bytes.
    pub fn quota_bytes(&self) -> i64 {
        match self {
            Self::Stream { quota_bytes, .. } => *quota_bytes,
            Self::Measure(output) => output.quota_bytes(),
        }
    }

    /// Original transport capability flags.
    pub fn transport_flags(&self) -> i32 {
        match self {
            Self::Stream {
                transport_flags, ..
            } => *transport_flags,
            Self::Measure(output) => output.transport_flags(),
        }
    }

    /// Returns the full-backup pipe only for stream mode. Measurement mode has no descriptor.
    pub fn data(&self) -> Option<&ParcelFileDescriptor> {
        match self {
            Self::Stream { data, .. } => Some(data),
            Self::Measure(_) => None,
        }
    }

    /// Adds bytes only while API-34 is preflighting `doMeasureFullBackup()`.
    pub fn add_measurement_size(&mut self, byte_count: i64) -> Result<(), String> {
        match self {
            Self::Measure(output) => output.add_size(byte_count),
            Self::Stream { .. } => Err(
                "Backup full stream output cannot accumulate a preflight measurement".to_owned(),
            ),
        }
    }

    /// Returns the accumulated size only for counting output.
    pub fn measurement_size_bytes(&self) -> Option<i64> {
        match self {
            Self::Stream { .. } => None,
            Self::Measure(output) => Some(output.size_bytes()),
        }
    }
}

impl NativeApplicationFullBackupMeasureOutput {
    /// Constructs a zero-byte full-backup measurement with the supplied quota and flags.
    pub fn new(quota_bytes: i64, transport_flags: i32) -> Self {
        Self {
            quota_bytes,
            transport_flags,
            size_bytes: 0,
        }
    }

    /// Transport-selected quota in bytes.
    pub fn quota_bytes(&self) -> i64 {
        self.quota_bytes
    }

    /// Original transport capability flags.
    pub fn transport_flags(&self) -> i32 {
        self.transport_flags
    }

    /// Returns the accumulated full-backup byte count.
    pub fn size_bytes(&self) -> i64 {
        self.size_bytes
    }

    /// Adds measured bytes, preserving the original range and overflow checks.
    pub fn add_size(&mut self, byte_count: i64) -> Result<(), String> {
        if byte_count < 0 {
            return Err("Backup full-measure byte count must be nonnegative".to_owned());
        }
        self.size_bytes = self
            .size_bytes
            .checked_add(byte_count)
            .ok_or_else(|| "Backup full-measure byte count overflowed AIDL long".to_owned())?;
        Ok(())
    }
}

/// Application-owned BackupAgent implementation. There is no Java class compatibility surface.
pub trait NativeApplicationBackupAgent: Send + 'static {
    /// Invokes the original create callback.
    fn on_create(&mut self, context: &BackupAgentCreationContext) -> Result<(), String>;

    /// Invokes the original backup callback.
    fn on_backup(
        &mut self,
        old_state: &ParcelFileDescriptor,
        data: &ParcelFileDescriptor,
        new_state: &ParcelFileDescriptor,
        quota_bytes: i64,
        transport_flags: i32,
    ) -> Result<(), String>;

    /// Shared API-34 `BackupAgent.onFullBackup()` callback for both stream and measurement mode.
    fn on_full_backup(
        &mut self,
        output: &mut NativeApplicationFullBackupOutput<'_>,
    ) -> Result<(), String>;

    /// Invokes the original quota exceeded callback.
    fn on_quota_exceeded(&mut self, backup_data_bytes: i64, quota_bytes: i64)
        -> Result<(), String>;

    /// Invokes the original restore callback.
    fn on_restore(
        &mut self,
        data: &ParcelFileDescriptor,
        source_version_code: u64,
        new_state: &ParcelFileDescriptor,
        excluded_keys: &[String],
    ) -> Result<(), String>;

    /// Invokes the original restore file callback.
    fn on_restore_file(
        &mut self,
        input: NativeApplicationRestoreFileInput<'_>,
    ) -> Result<(), String>;

    /// Invokes the original restore finished callback.
    fn on_restore_finished(&mut self) -> Result<(), String>;
    /// Invokes the original destroy callback.
    fn on_destroy(&mut self) -> Result<(), String>;
}

/// Real product factory for the package-specific agent or framework full-restore agent.
pub trait NativeBackupAgentFactory: Send + Sync + 'static {
    /// Constructs the declared agent or the original framework full-restore agent.
    fn instantiate(
        &self,
        context: &BackupAgentCreationContext,
        declared_agent_name: Option<&str>,
    ) -> Result<Box<dyn NativeApplicationBackupAgent>, String>;
}

/// ActivityThread main-Handler enqueue. Implementations must reject after process shutdown.
pub trait ActivityThreadMainScheduler: Send + Sync + 'static {
    /// Posts this operation onto the existing ActivityThread main Handler.
    fn post(&self, task: Box<dyn FnOnce() + Send + 'static>) -> Result<(), String>;
}

/// Process-shared queued-work and SharedPreferences-equivalent effects around agent calls.
pub trait BackupAgentQueuedWork: Send + Sync + 'static {
    /// Waits for the process's existing queued work.
    fn wait_for_queued_work(&self) -> Result<(), String>;
    /// Reloads the process's existing shared preferences after restore.
    fn reload_shared_state(&self) -> Result<(), String>;
}

/// Clears system_server's Binder identity for app code and restores it in a finally boundary.
pub trait BackupAgentCallingIdentity: Send + Sync + 'static {
    /// Clears the incoming Binder identity for this call and restores it afterward.
    fn call_with_application_identity(
        &self,
        call: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String>;
}

/// Native uncaught-agent-failure path. Production terminates the app so AMS observes process
/// death; returning success is forbidden.
pub trait BackupAgentProcessFailure: Send + Sync + 'static {
    /// Invokes the existing application-process fatal path for the agent failure.
    fn terminate_after_agent_failure(&self, package_name: &str, detail: &str)
        -> Result<(), String>;
}

/// Backup-owned callback endpoint supplied with every app-agent operation.
pub trait BackupAgentOperationCallback: Send + Sync + 'static {
    /// Reports completion to the original Backup operation endpoint.
    fn operation_complete(
        &self,
        target_user_id: i32,
        wire_token: i32,
        operation_generation: u64,
        result: i64,
    ) -> Result<(), String>;
}

/// AMS-owned callback for the main-thread create result.
pub trait BackupAgentConnectionCallback: Send + Sync + 'static {
    /// Reports the exact newly created endpoint to the AMS connection callback.
    fn agent_created(
        &self,
        connection_generation: u64,
        target_user_id: i32,
        package_name: &str,
        endpoint: Arc<dyn NativeBackupAgentEndpoint>,
    ) -> Result<(), String>;

    /// Reports construction failure to the AMS connection callback.
    fn agent_create_failed(
        &self,
        connection_generation: u64,
        target_user_id: i32,
        package_name: &str,
        detail: &str,
    ) -> Result<(), String>;
}

/// API-34 key/value backup call. All descriptors are transferred to the app endpoint.
pub struct AgentKeyValueBackupCall {
    /// AMS-issued connection generation selecting this agent.
    pub connection_generation: u64,
    /// Backup-issued generation selecting this operation.
    pub operation_generation: u64,
    /// User whose backup operation this call targets.
    pub target_user_id: i32,
    /// Backup OperationStorage token for this call.
    pub wire_token: i32,
    /// Transferred previous key/value backup state descriptor.
    pub old_state: ParcelFileDescriptor,
    /// Transferred or borrowed backup data descriptor.
    pub data: ParcelFileDescriptor,
    /// Transferred next key/value backup state descriptor.
    pub new_state: ParcelFileDescriptor,
    /// Transport-selected quota in bytes.
    pub quota_bytes: i64,
    /// Original transport capability flags.
    pub transport_flags: i32,
    /// Backup-owned completion endpoint retained through this call.
    pub callback: Arc<dyn BackupAgentOperationCallback>,
}

/// API-34 full-backup stream call. The endpoint writes the final four-byte EOD marker itself.
pub struct AgentFullBackupCall {
    /// AMS-issued connection generation selecting this agent.
    pub connection_generation: u64,
    /// Backup-issued generation selecting this operation.
    pub operation_generation: u64,
    /// User whose backup operation this call targets.
    pub target_user_id: i32,
    /// Backup OperationStorage token for this call.
    pub wire_token: i32,
    /// Transferred or borrowed backup data descriptor.
    pub data: ParcelFileDescriptor,
    /// Transport-selected quota in bytes.
    pub quota_bytes: i64,
    /// Original transport capability flags.
    pub transport_flags: i32,
    /// Backup-owned completion endpoint retained through this call.
    pub callback: Arc<dyn BackupAgentOperationCallback>,
}

/// API-34 full-backup preflight call. The completion result is the measured signed-long size.
pub struct AgentMeasureFullBackupCall {
    /// AMS-issued connection generation selecting this agent.
    pub connection_generation: u64,
    /// Backup-issued generation selecting this operation.
    pub operation_generation: u64,
    /// User whose backup operation this call targets.
    pub target_user_id: i32,
    /// Backup OperationStorage token for this call.
    pub wire_token: i32,
    /// Transport-selected quota in bytes.
    pub quota_bytes: i64,
    /// Original transport capability flags.
    pub transport_flags: i32,
    /// Backup-owned completion endpoint retained through this call.
    pub callback: Arc<dyn BackupAgentOperationCallback>,
}

/// API-34 quota-exceeded notification. It has its own BackupWait token and deadline.
pub struct AgentQuotaExceededCall {
    /// AMS-issued connection generation selecting this agent.
    pub connection_generation: u64,
    /// Backup-issued generation selecting this operation.
    pub operation_generation: u64,
    /// User whose backup operation this call targets.
    pub target_user_id: i32,
    /// Backup OperationStorage token for this call.
    pub wire_token: i32,
    /// Observed backup size reported to the quota callback.
    pub backup_data_bytes: i64,
    /// Transport-selected quota in bytes.
    pub quota_bytes: i64,
    /// Backup-owned completion endpoint retained through this call.
    pub callback: Arc<dyn BackupAgentOperationCallback>,
}

/// Key/value call carrier after Backup has filtered widget data and excluded entities.
///
/// API 34 `doRestoreWithExcludedKeys` has no quota parameter. Quota belongs to the backup calls,
/// so this restore-only adapter deliberately cannot invent or silently default one.
pub struct AgentKeyValueRestoreCall {
    /// AMS-issued connection generation selecting this agent.
    pub connection_generation: u64,
    /// Backup-issued generation selecting this operation.
    pub operation_generation: u64,
    /// Backup OperationStorage token for this call.
    pub wire_token: i32,
    /// Version code of the package whose data is restored.
    pub source_version_code: u64,
    /// Transferred or borrowed backup data descriptor.
    pub data: ParcelFileDescriptor,
    /// Transferred next key/value backup state descriptor.
    pub new_state: ParcelFileDescriptor,
    /// Keys excluded by the original restore policy.
    pub excluded_keys: Vec<String>,
    /// Backup-owned completion endpoint retained through this call.
    pub callback: Arc<dyn BackupAgentOperationCallback>,
}

/// One full-stream file call. OBB bytes never use this carrier.
pub struct AgentRestoreFileCall {
    /// AMS-issued connection generation selecting this agent.
    pub connection_generation: u64,
    /// Backup-issued generation selecting this operation.
    pub operation_generation: u64,
    /// Backup OperationStorage token for this call.
    pub wire_token: i32,
    /// Transferred or borrowed backup data descriptor.
    pub data: ParcelFileDescriptor,
    /// Restore-file byte count.
    pub size: u64,
    /// Original restore-file type.
    pub file_type: i32,
    /// Original backup storage domain.
    pub domain: String,
    /// Original domain-relative restore path.
    pub path: String,
    /// Original restore-file Unix mode bits.
    pub mode: u64,
    /// Original restore-file modification time in seconds.
    pub modified_time_seconds: u64,
    /// Backup-owned completion endpoint retained through this call.
    pub callback: Arc<dyn BackupAgentOperationCallback>,
}

/// One original restore-finished call and its retained completion endpoint.
pub struct AgentRestoreFinishedCall {
    /// AMS-issued connection generation selecting this agent.
    pub connection_generation: u64,
    /// Backup-issued generation selecting this operation.
    pub operation_generation: u64,
    /// Backup OperationStorage token for this call.
    pub wire_token: i32,
    /// Backup-owned completion endpoint retained through this call.
    pub callback: Arc<dyn BackupAgentOperationCallback>,
}

/// App-process Binder endpoint created and attached on the main Handler.
pub trait NativeBackupAgentEndpoint: Send + Sync + 'static {
    /// Invokes the original backup callback.
    fn do_backup(&self, call: AgentKeyValueBackupCall) -> Result<(), String>;
    /// Invokes the original full backup callback.
    fn do_full_backup(&self, call: AgentFullBackupCall) -> Result<(), String>;
    /// Invokes the original measure full backup callback.
    fn do_measure_full_backup(&self, call: AgentMeasureFullBackupCall) -> Result<(), String>;
    /// Invokes the original quota exceeded callback.
    fn do_quota_exceeded(&self, call: AgentQuotaExceededCall) -> Result<(), String>;
    /// Invokes the original restore callback.
    fn do_restore(&self, call: AgentKeyValueRestoreCall) -> Result<(), String>;
    /// Invokes the original restore file callback.
    fn do_restore_file(&self, call: AgentRestoreFileCall) -> Result<(), String>;
    /// Invokes the original restore finished callback.
    fn do_restore_finished(&self, call: AgentRestoreFinishedCall) -> Result<(), String>;
}

struct AgentEntry {
    context: BackupAgentCreationContext,
    connection_generation: u64,
    active: AtomicBool,
    agent: Mutex<Box<dyn NativeApplicationBackupAgent>>,
    queued_work: Arc<dyn BackupAgentQueuedWork>,
    identity: Arc<dyn BackupAgentCallingIdentity>,
    failure: Arc<dyn BackupAgentProcessFailure>,
}

impl AgentEntry {
    fn validate_call(&self, connection_generation: u64) -> Result<(), String> {
        if !self.active.load(Ordering::Acquire) {
            return Err(format!(
                "Backup agent {} was called after destroy",
                self.context.package_name
            ));
        }
        if connection_generation != self.connection_generation {
            return Err(format!(
                "stale Backup agent generation {connection_generation}; expected {}",
                self.connection_generation
            ));
        }
        Ok(())
    }

    fn finish_call(
        &self,
        callback: &dyn BackupAgentOperationCallback,
        wire_token: i32,
        operation_generation: u64,
        agent_result: Result<(), String>,
    ) -> Result<(), String> {
        // API 34 reports completion from the finally block even if app code threw. Backup then
        // observes the app process failure independently through AMS death.
        let callback_result = callback.operation_complete(
            self.context.target_user_id,
            wire_token,
            operation_generation,
            0,
        );
        if let Err(detail) = agent_result {
            let termination = self
                .failure
                .terminate_after_agent_failure(&self.context.package_name, &detail);
            return Err(match termination {
                Ok(()) => format!(
                    "fatal Backup agent failure handler returned for {}: {detail}",
                    self.context.package_name
                ),
                Err(failure) => format!(
                    "Backup agent {} failed: {detail}; process termination failed: {failure}",
                    self.context.package_name
                ),
            });
        }
        callback_result
    }

    fn validate_operation_call(
        &self,
        connection_generation: u64,
        operation_generation: u64,
        target_user_id: i32,
        wire_token: i32,
        operation_name: &str,
    ) -> Result<(), String> {
        self.validate_call(connection_generation)?;
        if target_user_id != self.context.target_user_id
            || operation_generation == 0
            || operation_generation > i64::MAX as u64
            || wire_token <= 0
        {
            return Err(format!(
                "Backup {operation_name} operation generation/token is invalid"
            ));
        }
        Ok(())
    }

    fn invoke_application<F>(&self, mut call: F) -> Result<(), String>
    where
        F: FnMut(&mut dyn NativeApplicationBackupAgent) -> Result<(), String>,
    {
        let mut application_result = Ok(());
        let identity_result = self.identity.call_with_application_identity(&mut || {
            application_result = call(lock_unpoisoned(&self.agent).as_mut());
            Ok(())
        });
        application_result.and(identity_result)
    }

    fn finish_backup_call(
        &self,
        callback: &dyn BackupAgentOperationCallback,
        wire_token: i32,
        operation_generation: u64,
        callback_result: i64,
        agent_result: Result<(), String>,
    ) -> Result<(), String> {
        // API 34 invokes the callback from the finally path.  A callback Binder failure is not a
        // replacement application result: Backup's OperationStorage will resolve the timeout or
        // death path if it cannot receive this acknowledgement.
        let _ = callback.operation_complete(
            self.context.target_user_id,
            wire_token,
            operation_generation,
            callback_result,
        );
        // The Java binder method then propagates its application exception to the synchronous
        // caller.  Do not manufacture a process death here: AMS reports genuine death on its
        // existing path, while the caller gives this direct invocation failure precedence over a
        // finally callback that may already have completed successfully (full/measure).
        agent_result
    }

    fn write_full_backup_end_marker(&self, data: &ParcelFileDescriptor) {
        // `BackupServiceBinder.doFullBackup()` writes this marker from its finally block even
        // after app failure.  An I/O failure is logged by Java but does not replace the app or
        // transport result, so this endpoint likewise preserves the callback result.
        if let Ok(marker) = duplicate_backup_agent_descriptor(data) {
            if let Ok(mut output) = marker.as_ref().try_clone() {
                let _ = output.write_all(&[0, 0, 0, 0]);
            }
        }
    }
}

impl NativeBackupAgentEndpoint for AgentEntry {
    fn do_backup(&self, call: AgentKeyValueBackupCall) -> Result<(), String> {
        self.validate_operation_call(
            call.connection_generation,
            call.operation_generation,
            call.target_user_id,
            call.wire_token,
            "key/value backup",
        )?;
        let application_result = self.invoke_application(|agent| {
            agent.on_backup(
                &call.old_state,
                &call.data,
                &call.new_state,
                call.quota_bytes,
                call.transport_flags,
            )
        });
        // Java waits in the finally block even when `onBackup()` failed. Preserve the app failure
        // if both paths fail, but do not skip queued work.
        let queued_work_result = self.queued_work.wait_for_queued_work();
        let agent_result = application_result.and(queued_work_result);
        let callback_result = if agent_result.is_ok() {
            BACKUP_AGENT_RESULT_SUCCESS
        } else {
            BACKUP_AGENT_RESULT_ERROR
        };
        self.finish_backup_call(
            call.callback.as_ref(),
            call.wire_token,
            call.operation_generation,
            callback_result,
            agent_result,
        )
        // Owned descriptors close here after the callback, including local-Binder dispatch.
    }

    fn do_full_backup(&self, call: AgentFullBackupCall) -> Result<(), String> {
        self.validate_operation_call(
            call.connection_generation,
            call.operation_generation,
            call.target_user_id,
            call.wire_token,
            "full backup",
        )?;
        // API 34 flushes SharedPreferences both before and after the full stream. All three
        // phases run even if an earlier one failed so the output has its required EOD marker.
        let before_result = self.queued_work.wait_for_queued_work();
        let mut output = NativeApplicationFullBackupOutput::stream(
            &call.data,
            call.quota_bytes,
            call.transport_flags,
        );
        let application_result = if before_result.is_ok() {
            self.invoke_application(|agent| agent.on_full_backup(&mut output))
        } else {
            Err("Backup full backup pre-call queued work failed".to_owned())
        };
        let after_result = self.queued_work.wait_for_queued_work();
        self.write_full_backup_end_marker(&call.data);
        // `doFullBackup()` reports zero from finally regardless of app exception; AMS/process
        // death and the pipe determine the later failure precedence.
        self.finish_backup_call(
            call.callback.as_ref(),
            call.wire_token,
            call.operation_generation,
            BACKUP_AGENT_RESULT_SUCCESS,
            before_result.and(application_result).and(after_result),
        )
    }

    fn do_measure_full_backup(&self, call: AgentMeasureFullBackupCall) -> Result<(), String> {
        self.validate_operation_call(
            call.connection_generation,
            call.operation_generation,
            call.target_user_id,
            call.wire_token,
            "full-backup measurement",
        )?;
        let mut output =
            NativeApplicationFullBackupOutput::measure(call.quota_bytes, call.transport_flags);
        let before_result = self.queued_work.wait_for_queued_work();
        let application_result = if before_result.is_ok() {
            self.invoke_application(|agent| agent.on_full_backup(&mut output))
        } else {
            Err("Backup full-measure pre-call queued work failed".to_owned())
        };
        // API 34 reports the accumulated `FullBackupDataOutput` size even on the exception path.
        self.finish_backup_call(
            call.callback.as_ref(),
            call.wire_token,
            call.operation_generation,
            output
                .measurement_size_bytes()
                .expect("measurement output must retain its size"),
            before_result.and(application_result),
        )
    }

    fn do_quota_exceeded(&self, call: AgentQuotaExceededCall) -> Result<(), String> {
        self.validate_operation_call(
            call.connection_generation,
            call.operation_generation,
            call.target_user_id,
            call.wire_token,
            "quota-exceeded",
        )?;
        let application_result = self.invoke_application(|agent| {
            agent.on_quota_exceeded(call.backup_data_bytes, call.quota_bytes)
        });
        let queued_work_result = self.queued_work.wait_for_queued_work();
        let agent_result = application_result.and(queued_work_result);
        let callback_result = if agent_result.is_ok() {
            BACKUP_AGENT_RESULT_SUCCESS
        } else {
            BACKUP_AGENT_RESULT_ERROR
        };
        self.finish_backup_call(
            call.callback.as_ref(),
            call.wire_token,
            call.operation_generation,
            callback_result,
            agent_result,
        )
    }

    fn do_restore(&self, call: AgentKeyValueRestoreCall) -> Result<(), String> {
        self.validate_call(call.connection_generation)?;
        if call.operation_generation == 0
            || call.operation_generation > i64::MAX as u64
            || call.wire_token <= 0
        {
            return Err("Backup restore operation generation must be nonzero".to_owned());
        }
        self.queued_work.wait_for_queued_work()?;
        let mut agent_result = Ok(());
        self.identity.call_with_application_identity(&mut || {
            let call_result = lock_unpoisoned(&self.agent).on_restore(
                &call.data,
                call.source_version_code,
                &call.new_state,
                &call.excluded_keys,
            );
            // API-34 reloads live SharedPreferences in the finally block before restoring the
            // incoming Binder identity, including when app code fails.
            let reload_result = self.queued_work.reload_shared_state();
            agent_result = call_result.and(reload_result);
            Ok(())
        })?;
        self.finish_call(
            call.callback.as_ref(),
            call.wire_token,
            call.operation_generation,
            agent_result,
        )
        // Owned descriptors close here after the callback, including local-Binder dispatch.
    }

    fn do_restore_file(&self, call: AgentRestoreFileCall) -> Result<(), String> {
        self.validate_call(call.connection_generation)?;
        if call.operation_generation == 0
            || call.operation_generation > i64::MAX as u64
            || call.wire_token <= 0
            || call.domain.is_empty()
            || call.path.is_empty()
        {
            return Err("Backup restore-file carrier is incomplete".to_owned());
        }
        let mut agent_result = Ok(());
        self.identity.call_with_application_identity(&mut || {
            let call_result =
                lock_unpoisoned(&self.agent).on_restore_file(NativeApplicationRestoreFileInput {
                    data: &call.data,
                    size: call.size,
                    file_type: call.file_type,
                    domain: &call.domain,
                    path: &call.path,
                    mode: call.mode,
                    modified_time_seconds: call.modified_time_seconds,
                });
            let wait_result = self.queued_work.wait_for_queued_work();
            let reload_result = self.queued_work.reload_shared_state();
            agent_result = call_result.and(wait_result).and(reload_result);
            Ok(())
        })?;
        self.finish_call(
            call.callback.as_ref(),
            call.wire_token,
            call.operation_generation,
            agent_result,
        )
    }

    fn do_restore_finished(&self, call: AgentRestoreFinishedCall) -> Result<(), String> {
        self.validate_call(call.connection_generation)?;
        if call.operation_generation == 0
            || call.operation_generation > i64::MAX as u64
            || call.wire_token <= 0
        {
            return Err("Backup restore-finished generation must be nonzero".to_owned());
        }
        let mut agent_result = Ok(());
        self.identity.call_with_application_identity(&mut || {
            let call_result = lock_unpoisoned(&self.agent).on_restore_finished();
            let wait_result = self.queued_work.wait_for_queued_work();
            agent_result = call_result.and(wait_result);
            Ok(())
        })?;
        self.finish_call(
            call.callback.as_ref(),
            call.wire_token,
            call.operation_generation,
            agent_result,
        )
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct AgentKey {
    target_user_id: i32,
    package_name: String,
}

#[derive(Default)]
struct ActivityThreadAgentState {
    agents: BTreeMap<AgentKey, Arc<AgentEntry>>,
}

/// ActivityThread-owned create/reuse/destroy state. Construction creates no thread.
pub struct ActivityThreadBackupAgentRuntime {
    scheduler: Arc<dyn ActivityThreadMainScheduler>,
    process: BackupAgentProcessIdentity,
    factory: Arc<dyn NativeBackupAgentFactory>,
    queued_work: Arc<dyn BackupAgentQueuedWork>,
    identity: Arc<dyn BackupAgentCallingIdentity>,
    failure: Arc<dyn BackupAgentProcessFailure>,
    state: Arc<Mutex<ActivityThreadAgentState>>,
}

impl ActivityThreadBackupAgentRuntime {
    /// Constructs the original per-process agent runtime without creating a thread.
    pub fn new(
        scheduler: Arc<dyn ActivityThreadMainScheduler>,
        process: BackupAgentProcessIdentity,
        factory: Arc<dyn NativeBackupAgentFactory>,
        queued_work: Arc<dyn BackupAgentQueuedWork>,
        identity: Arc<dyn BackupAgentCallingIdentity>,
        failure: Arc<dyn BackupAgentProcessFailure>,
    ) -> Result<Arc<Self>, String> {
        if process.process_name.is_empty() || process.package_names.is_empty() {
            return Err("ActivityThread Backup process identity is incomplete".to_owned());
        }
        if process.isolated || process.sdk_sandbox {
            return Err(
                "ActivityThread isolated process cannot construct Backup runtime".to_owned(),
            );
        }
        Ok(Arc::new(Self {
            scheduler,
            process,
            factory,
            queued_work,
            identity,
            failure,
            state: Arc::new(Mutex::new(ActivityThreadAgentState::default())),
        }))
    }

    /// Binder entry: validates immutable identity and posts creation onto ActivityThread main.
    pub fn schedule_create(
        self: &Arc<Self>,
        spec: AgentBindSpec,
        callback: Arc<dyn BackupAgentConnectionCallback>,
    ) -> Result<(), String> {
        self.process.validate_create(&spec)?;
        let runtime = Arc::clone(self);
        self.scheduler.post(Box::new(move || {
            runtime.create_on_main(spec, callback);
        }))
    }

    fn create_on_main(
        &self,
        spec: AgentBindSpec,
        callback: Arc<dyn BackupAgentConnectionCallback>,
    ) {
        let key = AgentKey {
            target_user_id: spec.package.target_user_id,
            package_name: spec.package.package_name.clone(),
        };
        let existing = lock_unpoisoned(&self.state).agents.get(&key).cloned();
        let result = if let Some(existing) = existing {
            if existing.connection_generation != spec.connection_generation {
                Err(format!(
                    "Backup agent {} is already attached under generation {}",
                    spec.package.package_name, existing.connection_generation
                ))
            } else {
                Ok(existing)
            }
        } else {
            let context = BackupAgentCreationContext {
                package_name: spec.package.package_name.clone(),
                process_name: spec.package.process_name.clone(),
                package_uid: spec.package.package_uid,
                target_user_id: spec.package.target_user_id,
                instantiated_user_id: spec.package.instantiated_user_id,
                mode: spec.mode,
                destination: spec.destination,
                restricted_backup_mode: self.process.restricted_backup_mode,
            };
            self.factory
                .instantiate(&context, spec.package.backup_agent_name.as_deref())
                .and_then(|mut agent| {
                    agent.on_create(&context)?;
                    let entry = Arc::new(AgentEntry {
                        context,
                        connection_generation: spec.connection_generation,
                        active: AtomicBool::new(true),
                        agent: Mutex::new(agent),
                        queued_work: Arc::clone(&self.queued_work),
                        identity: Arc::clone(&self.identity),
                        failure: Arc::clone(&self.failure),
                    });
                    lock_unpoisoned(&self.state)
                        .agents
                        .insert(key, Arc::clone(&entry));
                    Ok(entry)
                })
        };
        match result {
            Ok(endpoint) => {
                let endpoint: Arc<dyn NativeBackupAgentEndpoint> = endpoint;
                if callback
                    .agent_created(
                        spec.connection_generation,
                        spec.package.target_user_id,
                        &spec.package.package_name,
                        endpoint,
                    )
                    .is_err()
                {
                    self.destroy_on_main(
                        spec.package.target_user_id,
                        &spec.package.package_name,
                        spec.connection_generation,
                    );
                }
            }
            Err(error) => {
                // Backup-agent construction failure is reported without crashing ActivityThread,
                // matching API-34 backup/restore creation. Backup's bind wait then fails closed.
                let _ = callback.agent_create_failed(
                    spec.connection_generation,
                    spec.package.target_user_id,
                    &spec.package.package_name,
                    &error,
                );
            }
        }
    }

    /// Binder entry: removes the exact generation and calls `on_destroy` on main.
    pub fn schedule_destroy(
        self: &Arc<Self>,
        target_user_id: i32,
        package_name: String,
        connection_generation: u64,
    ) -> Result<(), String> {
        if target_user_id < 0
            || package_name.is_empty()
            || connection_generation == 0
            || connection_generation > i64::MAX as u64
        {
            return Err("Backup agent destroy carrier is invalid".to_owned());
        }
        let weak = Arc::downgrade(self);
        self.scheduler.post(Box::new(move || {
            if let Some(runtime) = Weak::upgrade(&weak) {
                runtime.destroy_on_main(target_user_id, &package_name, connection_generation);
            }
        }))
    }

    fn destroy_on_main(&self, target_user_id: i32, package_name: &str, connection_generation: u64) {
        let key = AgentKey {
            target_user_id,
            package_name: package_name.to_owned(),
        };
        let entry = {
            let mut state = lock_unpoisoned(&self.state);
            match state.agents.get(&key) {
                Some(entry) if entry.connection_generation == connection_generation => {
                    state.agents.remove(&key)
                }
                _ => None,
            }
        };
        if let Some(entry) = entry {
            entry.active.store(false, Ordering::Release);
            let _ = lock_unpoisoned(&entry.agent).on_destroy();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_backup_agent_framework::model::AgentPackageFacts;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct ImmediateMain;

    impl ActivityThreadMainScheduler for ImmediateMain {
        fn post(&self, task: Box<dyn FnOnce() + Send + 'static>) -> Result<(), String> {
            task();
            Ok(())
        }
    }

    struct TestAgent {
        creates: Arc<AtomicUsize>,
        finishes: Arc<AtomicUsize>,
        destroys: Arc<AtomicUsize>,
    }

    impl NativeApplicationBackupAgent for TestAgent {
        fn on_create(&mut self, _context: &BackupAgentCreationContext) -> Result<(), String> {
            self.creates.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn on_backup(
            &mut self,
            _old_state: &ParcelFileDescriptor,
            _data: &ParcelFileDescriptor,
            _new_state: &ParcelFileDescriptor,
            _quota_bytes: i64,
            _transport_flags: i32,
        ) -> Result<(), String> {
            Ok(())
        }

        fn on_full_backup(
            &mut self,
            _output: &mut NativeApplicationFullBackupOutput<'_>,
        ) -> Result<(), String> {
            Ok(())
        }

        fn on_quota_exceeded(
            &mut self,
            _backup_data_bytes: i64,
            _quota_bytes: i64,
        ) -> Result<(), String> {
            Ok(())
        }

        fn on_restore(
            &mut self,
            _data: &ParcelFileDescriptor,
            _source_version_code: u64,
            _new_state: &ParcelFileDescriptor,
            _excluded_keys: &[String],
        ) -> Result<(), String> {
            Ok(())
        }

        fn on_restore_file(
            &mut self,
            _input: NativeApplicationRestoreFileInput<'_>,
        ) -> Result<(), String> {
            Ok(())
        }

        fn on_restore_finished(&mut self) -> Result<(), String> {
            self.finishes.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn on_destroy(&mut self) -> Result<(), String> {
            self.destroys.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    struct TestFactory {
        creates: Arc<AtomicUsize>,
        finishes: Arc<AtomicUsize>,
        destroys: Arc<AtomicUsize>,
    }

    impl NativeBackupAgentFactory for TestFactory {
        fn instantiate(
            &self,
            _context: &BackupAgentCreationContext,
            _declared_agent_name: Option<&str>,
        ) -> Result<Box<dyn NativeApplicationBackupAgent>, String> {
            Ok(Box::new(TestAgent {
                creates: Arc::clone(&self.creates),
                finishes: Arc::clone(&self.finishes),
                destroys: Arc::clone(&self.destroys),
            }))
        }
    }

    struct TestQueuedWork;

    impl BackupAgentQueuedWork for TestQueuedWork {
        fn wait_for_queued_work(&self) -> Result<(), String> {
            Ok(())
        }

        fn reload_shared_state(&self) -> Result<(), String> {
            Ok(())
        }
    }

    struct TestIdentity;

    impl BackupAgentCallingIdentity for TestIdentity {
        fn call_with_application_identity(
            &self,
            call: &mut dyn FnMut() -> Result<(), String>,
        ) -> Result<(), String> {
            call()
        }
    }

    struct TestFailure;

    impl BackupAgentProcessFailure for TestFailure {
        fn terminate_after_agent_failure(
            &self,
            _package_name: &str,
            _detail: &str,
        ) -> Result<(), String> {
            Err("test process termination".to_owned())
        }
    }

    #[derive(Default)]
    struct ConnectionResult {
        endpoint: Mutex<Option<Arc<dyn NativeBackupAgentEndpoint>>>,
        failures: AtomicUsize,
    }

    impl BackupAgentConnectionCallback for ConnectionResult {
        fn agent_created(
            &self,
            _connection_generation: u64,
            _target_user_id: i32,
            _package_name: &str,
            endpoint: Arc<dyn NativeBackupAgentEndpoint>,
        ) -> Result<(), String> {
            *lock_unpoisoned(&self.endpoint) = Some(endpoint);
            Ok(())
        }

        fn agent_create_failed(
            &self,
            _connection_generation: u64,
            _target_user_id: i32,
            _package_name: &str,
            _detail: &str,
        ) -> Result<(), String> {
            self.failures.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    struct OperationResult(AtomicUsize);

    impl BackupAgentOperationCallback for OperationResult {
        fn operation_complete(
            &self,
            _target_user_id: i32,
            _wire_token: i32,
            _operation_generation: u64,
            _result: i64,
        ) -> Result<(), String> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    fn bind_spec() -> AgentBindSpec {
        AgentBindSpec {
            connection_generation: 7,
            package: AgentPackageFacts {
                package_name: "com.example".to_owned(),
                process_name: "com.example".to_owned(),
                package_uid: 1_010_001,
                target_user_id: 10,
                instantiated_user_id: 10,
                backup_agent_name: Some(".Agent".to_owned()),
                se_info: "default:targetSdkVersion=34:complete".to_owned(),
                component_enabled: true,
                shared_uid: false,
                direct_boot_aware: false,
                platform_or_system_ui_singleton: false,
                target_user_running: true,
                target_user_unlocked: true,
                device_encrypted_storage_ready: true,
                credential_encrypted_storage_ready: true,
                process_isolated: false,
                sdk_sandbox: false,
                core_uid: false,
                kill_after_backup: true,
                kill_after_restore: true,
                allow_clear_user_data: true,
                allow_clear_user_data_on_failed_restore: true,
            },
            mode: AgentOperationMode::KeyValueRestore,
            destination: AgentBackupDestination::Cloud,
        }
    }

    #[test]
    fn create_reuse_finish_and_destroy_preserve_main_owned_generation() {
        let creates = Arc::new(AtomicUsize::new(0));
        let finishes = Arc::new(AtomicUsize::new(0));
        let destroys = Arc::new(AtomicUsize::new(0));
        let runtime = ActivityThreadBackupAgentRuntime::new(
            Arc::new(ImmediateMain),
            BackupAgentProcessIdentity {
                process_name: "com.example".to_owned(),
                uid: 1_010_001,
                instantiated_user_id: 10,
                package_names: BTreeSet::from(["com.example".to_owned()]),
                isolated: false,
                sdk_sandbox: false,
                restricted_backup_mode: false,
            },
            Arc::new(TestFactory {
                creates: Arc::clone(&creates),
                finishes: Arc::clone(&finishes),
                destroys: Arc::clone(&destroys),
            }),
            Arc::new(TestQueuedWork),
            Arc::new(TestIdentity),
            Arc::new(TestFailure),
        )
        .unwrap();
        let connection = Arc::new(ConnectionResult::default());
        runtime
            .schedule_create(bind_spec(), connection.clone())
            .unwrap();
        runtime
            .schedule_create(bind_spec(), connection.clone())
            .unwrap();
        assert_eq!(creates.load(Ordering::SeqCst), 1);

        let endpoint = lock_unpoisoned(&connection.endpoint).clone().unwrap();
        let completion = Arc::new(OperationResult(AtomicUsize::new(0)));
        endpoint
            .do_restore_finished(AgentRestoreFinishedCall {
                connection_generation: 7,
                operation_generation: 9,
                wire_token: 11,
                callback: completion.clone(),
            })
            .unwrap();
        assert_eq!(finishes.load(Ordering::SeqCst), 1);
        assert_eq!(completion.0.load(Ordering::SeqCst), 1);

        runtime
            .schedule_destroy(10, "com.example".to_owned(), 7)
            .unwrap();
        assert_eq!(destroys.load(Ordering::SeqCst), 1);
        assert!(endpoint
            .do_restore_finished(AgentRestoreFinishedCall {
                connection_generation: 7,
                operation_generation: 10,
                wire_token: 12,
                callback: completion,
            })
            .is_err());
    }

    #[test]
    fn shared_uid_process_still_rejects_package_not_loaded_into_process() {
        let mut spec = bind_spec();
        spec.package.shared_uid = true;
        spec.package.package_name = "com.other".to_owned();
        let process = BackupAgentProcessIdentity {
            process_name: "com.example".to_owned(),
            uid: 1_010_001,
            instantiated_user_id: 10,
            package_names: BTreeSet::from(["com.example".to_owned()]),
            isolated: false,
            sdk_sandbox: false,
            restricted_backup_mode: false,
        };
        assert!(process.validate_create(&spec).is_err());
    }

    #[test]
    fn full_backup_measurement_uses_the_same_output_contract_as_the_stream_callback() {
        let mut output = NativeApplicationFullBackupOutput::measure(1_024, 0x40);
        assert_eq!(output.quota_bytes(), 1_024);
        assert_eq!(output.transport_flags(), 0x40);
        assert_eq!(output.data(), None);
        output.add_measurement_size(17).unwrap();
        output.add_measurement_size(23).unwrap();
        assert_eq!(output.measurement_size_bytes(), Some(40));
    }
}
