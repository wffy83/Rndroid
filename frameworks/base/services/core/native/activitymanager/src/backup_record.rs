// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/BackupRecord.java
// Copyright (C) 2009 The Android Open Source Project

//! API-34 ActivityManager `BackupRecord` and BackupAgent process lifecycle authority.
//!
//! AMS owns only the current per-target-user record, its ProcessRecord/OOM/hosting projection,
//! and canonical ActivityThread routing. Backup/UBMS owns connection waiting, timeout,
//! cancellation, agent operation tokens, and the agent data Binder.

#![allow(missing_docs)]

use binder::{BinderFeatures, Interface, SpIBinder, Strong};
use crate::native_activity_manager_runtime::oom_adjuster::OomAdjusterAuthority;
use crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority;
use crate::native_activity_manager_runtime::process::{
    BackupAgentConnectionCallback, BackupRecordPackageFacts, BackupRecordProcessLifecycleSource,
    BackupRecordRequest, BackupRecordSnapshot, HostingRecord, HostingType, ProcessListAuthority,
    ProcessSnapshot,
};
use crate::native_activity_manager_runtime::user_controller::{
    IncomingUserMode, UserControllerAuthority,
};
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::INativeApplicationThread::INativeApplicationThread;
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::INativeBackupAgent::INativeBackupAgent;
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::INativeBackupAgentConnectionCallback::{
    BnNativeBackupAgentConnectionCallback, INativeBackupAgentConnectionCallback,
};
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::NativeBackupAgentBindRequest::NativeBackupAgentBindRequest;
use crate::native_backup_ams_agent_adapter::{
    AgentBackupDestination, AgentBindRequest, AgentBindSpec, AgentOperationMode, AgentPackageFacts,
    AgentTeardownPolicy,
};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_handler_runtime::{Handler, MessageOptions, TypedEventDispatcher, TypedHandler};
use crate::native_package_service::activity_manager_consumer::{
    BackupAgentProcessStartPackageFactsSource, BackupAgentProcessStartQuery,
    BackupAgentSingletonPackageProjection, BackupAgentSingletonPackageQuery,
    BackupAgentSingletonPackageSource, PackageBackupAgentProcessStartProjection,
};
use std::sync::{Arc, Mutex, Weak};

const CONFIRM_FULL_BACKUP: &str = "android.permission.CONFIRM_FULL_BACKUP";
const PLATFORM_PACKAGE_NAME: &str = "android";
const FIRST_APPLICATION_UID: u32 = 10_000;
const COMPONENT_ENABLED_STATE_DISABLED: i32 = 2;
const COMPONENT_ENABLED_STATE_DISABLED_USER: i32 = 3;
const COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED: i32 = 4;

/// Mandatory PackageManagerInternal seam absent from Backup's caller-supplied facts.
pub trait BackupAgentPackageSource:
    BackupAgentProcessStartPackageFactsSource + BackupAgentSingletonPackageSource
{
}

/// Mandatory complete PackageManagerInternal mutation path for Backup's unstop transition.
/// A read-only component consumer or partial stopped-bit setter must not implement this seam.
pub trait BackupAgentPackageMutationSource: Send + Sync + 'static {
    fn clear_stopped_for_backup(&self, package_name: &str, user_id: u32) -> Result<(), String>;
}

/// Mandatory real JobSchedulerInternal LocalService. AMS never mirrors its backing-UID set.
pub trait BackupJobSchedulerInternalSource: Send + Sync + 'static {
    fn add_backing_up_uid(&self, uid: u32);
    fn remove_backing_up_uid(&self, uid: u32);
    fn clear_all_backing_up_uids(&self);
}

/// StorageManager's current per-user key/data preparation facts.
pub trait BackupAgentStorageSource: Send + Sync + 'static {
    fn agent_storage_ready(&self, target_user_id: u32) -> Result<(bool, bool), String>;
}

#[derive(Clone)]
pub struct BackupAgentBindPublication {
    pub spec: AgentBindSpec,
    pub process: ProcessSnapshot,
}

// Keep the Handler payload inline to preserve its existing allocation, OOM, and delivery ordering.
#[allow(clippy::large_enum_variant)]
enum BackupRecordEvent {
    Create {
        record: BackupRecordSnapshot,
        process: ProcessSnapshot,
    },
    Disconnected {
        record: BackupRecordSnapshot,
    },
}

struct BackupRecordEventDispatcher {
    authority: Weak<BackupRecordAuthorityInner>,
}

impl TypedEventDispatcher<BackupRecordEvent> for BackupRecordEventDispatcher {
    fn dispatch(&self, event: BackupRecordEvent) {
        let Some(inner) = self.authority.upgrade() else {
            return;
        };
        ActivityManagerBackupRecordAuthority { inner }.handle_event(event);
    }
}

struct BackupRecordConnectionCallback {
    authority: Weak<BackupRecordAuthorityInner>,
}

impl Interface for BackupRecordConnectionCallback {}

impl INativeBackupAgentConnectionCallback for BackupRecordConnectionCallback {
    fn r#agentCreated(
        &self,
        connection_generation: i64,
        target_user_id: i32,
        package_name: &str,
        agent: &Strong<dyn INativeBackupAgent>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let Some(authority) = self.authority.upgrade() else {
            return Ok(());
        };
        let (Ok(connection_generation), Ok(target_user_id)) = (
            u64::try_from(connection_generation),
            u32::try_from(target_user_id),
        ) else {
            return Ok(());
        };
        ActivityManagerBackupRecordAuthority { inner: authority }.agent_created(
            connection_generation,
            target_user_id,
            package_name,
            transaction.calling_pid(),
            transaction.calling_uid(),
            agent.as_binder(),
        );
        Ok(())
    }

    fn r#agentCreateFailed(
        &self,
        connection_generation: i64,
        target_user_id: i32,
        package_name: &str,
        detail: &str,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let Some(authority) = self.authority.upgrade() else {
            return Ok(());
        };
        let (Ok(connection_generation), Ok(target_user_id)) = (
            u64::try_from(connection_generation),
            u32::try_from(target_user_id),
        ) else {
            return Ok(());
        };
        ActivityManagerBackupRecordAuthority { inner: authority }.agent_create_failed(
            connection_generation,
            target_user_id,
            package_name,
            transaction.calling_pid(),
            transaction.calling_uid(),
            detail.to_owned(),
        );
        Ok(())
    }
}

struct BackupRecordAuthorityInner {
    processes: ProcessListAuthority,
    oom_adjuster: Arc<OomAdjusterAuthority>,
    permissions: Arc<ActivityManagerPermissionAuthority>,
    users: UserControllerAuthority,
    package: Arc<dyn BackupAgentPackageSource>,
    package_mutation: BackupPackageMutationAttachment,
    storage: BackupStorageAttachment,
    jobs: BackupJobSchedulerAttachment,
    events: TypedHandler<BackupRecordEvent>,
    application_callback: Strong<dyn INativeBackupAgentConnectionCallback>,
}

struct BackupPackageMutationAttachment {
    source: Mutex<Option<Arc<dyn BackupAgentPackageMutationSource>>>,
}

impl BackupPackageMutationAttachment {
    fn new() -> Self {
        Self {
            source: Mutex::new(None),
        }
    }

    fn attach(&self, source: Arc<dyn BackupAgentPackageMutationSource>) -> Result<(), String> {
        let mut slot = self
            .source
            .lock()
            .map_err(|_| "Backup Package-mutation attachment lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("Backup Package-mutation source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    fn source(&self) -> Result<Arc<dyn BackupAgentPackageMutationSource>, String> {
        self.source
            .lock()
            .map_err(|_| "Backup Package-mutation attachment lock is poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Backup Package-mutation source is not attached".to_owned())
    }

    fn ensure_attached(&self) -> Result<(), String> {
        self.source().map(|_| ())
    }
}

struct BackupStorageAttachment {
    source: Mutex<Option<Arc<dyn BackupAgentStorageSource>>>,
}

impl BackupStorageAttachment {
    fn new() -> Self {
        Self {
            source: Mutex::new(None),
        }
    }

    fn attach(&self, source: Arc<dyn BackupAgentStorageSource>) -> Result<(), String> {
        let mut slot = self
            .source
            .lock()
            .map_err(|_| "Backup Storage attachment lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("Backup Storage source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    fn source(&self) -> Result<Arc<dyn BackupAgentStorageSource>, String> {
        self.source
            .lock()
            .map_err(|_| "Backup Storage attachment lock is poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Backup Storage source is not attached".to_owned())
    }

    fn ensure_attached(&self) -> Result<(), String> {
        self.source().map(|_| ())
    }
}

struct BackupJobSchedulerAttachment {
    source: Mutex<Option<Arc<dyn BackupJobSchedulerInternalSource>>>,
}

impl BackupJobSchedulerAttachment {
    fn new() -> Self {
        Self {
            source: Mutex::new(None),
        }
    }

    fn attach(&self, source: Arc<dyn BackupJobSchedulerInternalSource>) -> Result<(), String> {
        let mut slot = self
            .source
            .lock()
            .map_err(|_| "Backup JobScheduler attachment lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("Backup JobScheduler source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    fn source(&self) -> Result<Arc<dyn BackupJobSchedulerInternalSource>, String> {
        self.source
            .lock()
            .map_err(|_| "Backup JobScheduler attachment lock is poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Backup JobScheduler source is not attached".to_owned())
    }

    fn ensure_attached(&self) -> Result<(), String> {
        self.source().map(|_| ())
    }
}

#[derive(Clone)]
pub struct ActivityManagerBackupRecordAuthority {
    inner: Arc<BackupRecordAuthorityInner>,
}

impl ActivityManagerBackupRecordAuthority {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        processes: ProcessListAuthority,
        oom_adjuster: Arc<OomAdjusterAuthority>,
        permissions: Arc<ActivityManagerPermissionAuthority>,
        users: UserControllerAuthority,
        package: Arc<dyn BackupAgentPackageSource>,
        activity_manager_main_handler: &Handler,
    ) -> Self {
        let inner = Arc::new_cyclic(|weak| {
            let callback = BnNativeBackupAgentConnectionCallback::new_binder(
                BackupRecordConnectionCallback {
                    authority: weak.clone(),
                },
                BinderFeatures::default(),
            );
            BackupRecordAuthorityInner {
                processes: processes.clone(),
                oom_adjuster,
                permissions,
                users,
                package,
                package_mutation: BackupPackageMutationAttachment::new(),
                storage: BackupStorageAttachment::new(),
                jobs: BackupJobSchedulerAttachment::new(),
                events: activity_manager_main_handler.typed(Arc::new(
                    BackupRecordEventDispatcher {
                        authority: weak.clone(),
                    },
                )),
                application_callback: callback,
            }
        });
        let authority = Self { inner };
        let lifecycle: Arc<dyn BackupRecordProcessLifecycleSource> = Arc::new(authority.clone());
        processes.attach_backup_record_lifecycle(lifecycle);
        authority
    }

    pub fn attach_package_mutation_source(
        &self,
        source: Arc<dyn BackupAgentPackageMutationSource>,
    ) -> Result<(), String> {
        self.inner.package_mutation.attach(source)
    }

    pub fn attach_storage_source(
        &self,
        source: Arc<dyn BackupAgentStorageSource>,
    ) -> Result<(), String> {
        self.inner.storage.attach(source)
    }

    pub fn attach_job_scheduler_source(
        &self,
        source: Arc<dyn BackupJobSchedulerInternalSource>,
    ) -> Result<(), String> {
        self.inner.jobs.attach(source)
    }

    /// Host gate immediately before BackupManager can issue its first agent bind.
    pub fn ensure_late_sources_attached(&self) -> Result<(), String> {
        self.inner.package_mutation.ensure_attached()?;
        self.inner.storage.ensure_attached()?;
        self.inner.jobs.ensure_attached()
    }

    /// Starts/reuses and publishes the exact AMS target, then returns immediately. There is no
    /// timeout parameter and no AMS-owned connection wait.
    pub fn begin_bind(
        &self,
        request: AgentBindRequest,
        callback: Arc<dyn BackupAgentConnectionCallback>,
    ) -> Result<BackupAgentBindPublication, String> {
        let transaction = BinderTransactionContext::capture();
        let caller_pid = transaction.calling_pid();
        let caller_uid = transaction.calling_uid();
        let caller_uid_signed = i32::try_from(caller_uid)
            .map_err(|_| format!("Android UID {caller_uid} exceeds the signed range"))?;
        if !self.inner.permissions.check_permission(
            Some(CONFIRM_FULL_BACKUP),
            caller_pid,
            caller_uid_signed,
        )? {
            return Err(format!(
                "Permission Denial: bindBackupAgent from pid={caller_pid}, uid={caller_uid} requires {CONFIRM_FULL_BACKUP}"
            ));
        }
        if request.package.package_name.is_empty() || request.package.target_user_id < 0 {
            return Err("Backup agent request identity is invalid".to_owned());
        }
        // Resolve all three later owners before Package or BackupRecord state changes. The local
        // Arcs outlive this call, and no attachment lock is held across an owner invocation or the
        // AMS/OOM critical section.
        let package_mutation = self.inner.package_mutation.source()?;
        let storage = self.inner.storage.source()?;
        let jobs = self.inner.jobs.source()?;
        let target_user_id = u32::try_from(request.package.target_user_id)
            .map_err(|_| "Backup target user is invalid".to_owned())?;
        let initial_singleton =
            self.resolve_singleton_package(&request.package.package_name, target_user_id, None)?;
        let instantiated_user_id = initial_singleton.instantiated_user_id;

        let initial_projection = self
            .resolve_package(
                &request.package.package_name,
                target_user_id,
                instantiated_user_id,
                Some(initial_singleton.package_generation),
            )?
            .ok_or_else(|| {
                format!(
                    "Unable to bind backup agent for {}",
                    request.package.package_name
                )
            })?;
        validate_singleton_process_projection(&initial_singleton, &initial_projection)?;
        reject_disabled_agent(&initial_projection)?;
        let mode = request.mode;
        let destination = request.destination;
        let (publication, authoritative_package) = self.inner.oom_adjuster.commit_backup_record(
            || {
                // API 34 performs this Package mutation under the same AMS monitor that publishes
                // BackupRecord. Re-project after the mutation; never retain the pre-stop row.
                if let Err(message) = package_mutation.clear_stopped_for_backup(
                    &initial_projection.process.package_name,
                    instantiated_user_id,
                ) {
                    log::warn!(
                        "Failed trying to unstop package {}: {message}",
                        initial_projection.process.package_name
                    );
                }
                let singleton_projection = self.resolve_singleton_package(
                    &request.package.package_name,
                    target_user_id,
                    None,
                )?;
                let projection = self
                    .resolve_package(
                        &request.package.package_name,
                        target_user_id,
                        singleton_projection.instantiated_user_id,
                        Some(singleton_projection.package_generation),
                    )?
                    .ok_or_else(|| {
                        "Backup package disappeared after clearing stopped state".to_owned()
                    })?;
                validate_singleton_process_projection(&singleton_projection, &projection)?;
                reject_disabled_agent(&projection)?;
                let process_start = self
                    .inner
                    .package
                    .backup_agent_process_start_spec(&projection)?;
                validate_process_start_projection(&projection, &process_start)?;
                let target_user_running = self.inner.users.is_user_running(target_user_id);
                let target_user_unlocked = self
                    .inner
                    .users
                    .is_user_unlocking_or_unlocked(target_user_id)?;
                let (device_encrypted_storage_ready, credential_encrypted_storage_ready) =
                    storage.agent_storage_ready(target_user_id)?;
                let singleton = singleton_decision(&singleton_projection);
                let authoritative_package = agent_package_facts(
                    &projection,
                    singleton,
                    target_user_running,
                    target_user_unlocked,
                    device_encrypted_storage_ready,
                    credential_encrypted_storage_ready,
                    &request.package,
                );
                if request.package != authoritative_package {
                    return Err(
                        "Backup request Package/User/singleton facts are not current AMS authority facts"
                            .to_owned(),
                    );
                }
                AgentBindRequest {
                    package: authoritative_package.clone(),
                    mode,
                    destination,
                }
                .validate()?;
                let package = backup_record_package_facts(
                    &singleton_projection,
                    &projection,
                    process_start,
                );
                let hosting_name = match mode {
                    AgentOperationMode::KeyValueBackup | AgentOperationMode::KeyValueRestore => {
                        let agent = package.backup_agent_name.as_ref().ok_or_else(|| {
                            format!(
                                "Backup package {} has no declared agent",
                                request.package.package_name
                            )
                        })?;
                        format!("{}/{}", request.package.package_name, agent)
                    }
                    AgentOperationMode::FullBackup | AgentOperationMode::FullRestore => {
                        "android/FullBackupAgent".to_owned()
                    }
                };
                Ok((
                    BackupRecordRequest {
                        package,
                        backup_mode: mode.application_thread_mode(),
                        backup_destination: match destination {
                            AgentBackupDestination::Cloud => 0,
                            AgentBackupDestination::DeviceTransfer => 1,
                        },
                        restricted_mode_if_new_process: mode.restricted_if_new_process(),
                        platform_or_system_ui_singleton: singleton,
                        target_user_running,
                        target_user_unlocked,
                        device_encrypted_storage_ready,
                        credential_encrypted_storage_ready,
                        connection_callback: callback,
                    },
                    HostingRecord::new(HostingType::Backup, Some(hosting_name)),
                    authoritative_package,
                ))
            },
            |record, process| self.schedule_create_backup_agent_committed(record, process),
        )?;

        // JobSchedulerInternal is a mandatory LocalService and is always called outside AMS lock.
        if let Some(uid) = publication.replaced_backup_uid {
            jobs.remove_backing_up_uid(uid);
        }
        if let Some(uid) = publication.backing_up_uid {
            jobs.add_backing_up_uid(uid);
        }

        let spec = AgentBindSpec {
            connection_generation: publication.record.connection_generation,
            package: authoritative_package,
            mode,
            destination,
        };
        spec.validate()?;
        Ok(BackupAgentBindPublication {
            spec,
            process: publication.record.process,
        })
    }

    /// API-34 unbind state transition. OOM runs before target deletion and canonical destroy stays
    /// in the same AMS transaction; JobScheduler and the optional exact-generation process kill
    /// follow after unlock.
    pub fn teardown_backup_agent(
        &self,
        spec: &AgentBindSpec,
        policy: AgentTeardownPolicy,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // Preserve old Native-only diagnostics as diagnostics, not invented Android
        // Throwables. Component-death errors below already carry their original lease.
        let diagnostic = |message: String| native_framework::native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, message));
        let transaction = BinderTransactionContext::capture();
        let caller_uid = i32::try_from(transaction.calling_uid())
            .map_err(|_| diagnostic("Backup unbind caller UID exceeds Android int".to_owned()))?;
        if !self.inner.permissions.check_permission(
            Some(CONFIRM_FULL_BACKUP),
            transaction.calling_pid(),
            caller_uid,
        ).map_err(diagnostic)? {
            return Err(diagnostic(format!(
                "Permission Denial: unbindBackupAgent requires {CONFIRM_FULL_BACKUP}"
            )));
        }
        let target_user_id = u32::try_from(spec.package.target_user_id)
            .map_err(|_| diagnostic("Backup unbind target user is invalid".to_owned()))?;
        let Some(current) = self.inner.processes.backup_record(target_user_id) else {
            return Ok(());
        };
        if current.connection_generation != spec.connection_generation
            || current.package_name() != spec.package.package_name
        {
            return Ok(());
        }
        let jobs = self.inner.jobs.source().map_err(diagnostic)?;
        let Some(unbound) = self.inner.oom_adjuster.commit_unbind_backup_record(
            target_user_id,
            &spec.package.package_name,
            Some(spec.connection_generation),
            |unbound| {
                if let Some(application_thread) = unbound.application_thread.clone() {
                    if let Err(message) = self.schedule_destroy_backup_agent_with_thread(
                        &unbound.record,
                        application_thread,
                    ) {
                        log::warn!("{message}");
                    }
                }
            },
        ) else {
            return Ok(());
        };
        jobs.remove_backing_up_uid(unbound.record.package_uid());
        if policy == AgentTeardownPolicy::KillNonCore
            && unbound.record.package.app_id >= FIRST_APPLICATION_UID
        {
            if let Some(application_thread) = unbound.application_thread {
                self.inner.processes.kill_application_thread_process(
                    &application_thread,
                    "kill after backup/restore",
                )?;
            }
        }
        Ok(())
    }

    /// Backup/UBMS calls this after its own bind timeout/cancellation. AMS never schedules one.
    pub fn clear_pending_backup(&self, target_user_id: u32) -> Result<(), String> {
        let jobs = self.inner.jobs.source()?;
        let _ = self
            .inner
            .processes
            .clear_pending_backup_record(target_user_id);
        // API 34 clears the entire backing-UID authority, not only the removed generation.
        jobs.clear_all_backing_up_uids();
        Ok(())
    }

    pub fn stop_user(&self, target_user_id: u32) -> Result<(), String> {
        self.clear_pending_backup(target_user_id)
    }

    pub fn restricted_backup_mode_for_attach(
        &self,
        process: &ProcessSnapshot,
    ) -> Result<bool, String> {
        let Some((restricted, record)) =
            self.inner.processes.restricted_backup_mode_for_attach(process)
        else {
            return Ok(false);
        };
        if !restricted {
            return Ok(false);
        }
        if !self.package_record_is_current(&record)? {
            return Err("BackupRecord Package generation is stale during attach".to_owned());
        }
        Ok(restricted)
    }

    fn post_event(&self, event: BackupRecordEvent) -> Result<(), String> {
        self.inner
            .events
            .send(event, MessageOptions::default())
            .map_err(|error| format!("AMS main Handler rejected BackupRecord event: {error}"))
    }

    fn handle_event(&self, event: BackupRecordEvent) {
        match event {
            BackupRecordEvent::Create { record, process } => {
                self.schedule_create_backup_agent_now(record, process)
            }
            BackupRecordEvent::Disconnected { record } => {
                record.connection_callback.agent_disconnected(
                    record.connection_generation,
                    record.target_user_id(),
                    record.package_name(),
                );
            }
        }
    }

    fn schedule_create_backup_agent_now(
        &self,
        record: BackupRecordSnapshot,
        process: ProcessSnapshot,
    ) {
        let current = self
            .inner
            .processes
            .backup_record(record.target_user_id())
            .filter(|current| {
                current.connection_generation == record.connection_generation
                    && current.process.pid == process.pid
                    && current.process.start_seq == process.start_seq
                    && current.process.application_thread == process.application_thread
            });
        if current.is_none() {
            return;
        }
        match self.package_record_is_current(&record) {
            Ok(true) => {}
            Ok(false) => {
                record.connection_callback.agent_create_failed(
                    record.connection_generation,
                    record.target_user_id(),
                    record.package_name(),
                    "BackupRecord Package generation became stale".to_owned(),
                );
                return;
            }
            Err(message) => {
                record.connection_callback.agent_create_failed(
                    record.connection_generation,
                    record.target_user_id(),
                    record.package_name(),
                    message,
                );
                return;
            }
        }
        let Some(application_thread) = process.application_thread else {
            return;
        };
        if let Err(message) =
            self.schedule_create_backup_agent_with_thread(&record, application_thread)
        {
            record.connection_callback.agent_create_failed(
                record.connection_generation,
                record.target_user_id(),
                record.package_name(),
                message,
            );
        }
    }

    /// Called only from OomAdjuster's existing-guard commit path. Revalidate Package immediately
    /// before the canonical call; a stale generation is left for Backup's timeout/cancellation
    /// owner and never reported through the callback while AMS holds its lock.
    fn schedule_create_backup_agent_committed(
        &self,
        record: &BackupRecordSnapshot,
        process: &ProcessSnapshot,
    ) {
        match self.package_record_is_current(record) {
            Ok(true) => {}
            Ok(false) => {
                log::warn!("BackupRecord Package generation became stale before attached create");
                return;
            }
            Err(message) => {
                log::warn!("BackupRecord Package revalidation failed before create: {message}");
                return;
            }
        }
        let Some(application_thread) = process.application_thread.clone() else {
            return;
        };
        // API 34 catches this RemoteException while holding AMS and lets Backup's bind timeout
        // resolve it. Never invoke the Backup-owned capability from inside AMS's lock.
        if let Err(message) =
            self.schedule_create_backup_agent_with_thread(record, application_thread)
        {
            log::warn!("{message}");
        }
    }

    fn schedule_create_backup_agent_with_thread(
        &self,
        record: &BackupRecordSnapshot,
        application_thread: SpIBinder,
    ) -> Result<(), String> {
        application_thread
            .into_interface::<dyn INativeApplicationThread>()
            .map_err(|status| format!("invalid Native application thread: {status:?}"))
            .and_then(|thread| {
                thread
                    .r#scheduleCreateBackupAgent(
                        &backup_agent_bind_request(record)?,
                        &self.inner.application_callback,
                    )
                    .map_err(|status| format!("scheduleCreateBackupAgent failed: {status:?}"))
            })
    }

    fn schedule_destroy_backup_agent_with_thread(
        &self,
        record: &BackupRecordSnapshot,
        application_thread: SpIBinder,
    ) -> Result<(), String> {
        application_thread
            .into_interface::<dyn INativeApplicationThread>()
            .map_err(|status| format!("invalid Native application thread: {status:?}"))?
            .r#scheduleDestroyBackupAgent(
                i32::try_from(record.target_user_id())
                    .map_err(|_| "Backup target user exceeds AIDL int".to_owned())?,
                record.package_name(),
                i64::try_from(record.connection_generation)
                    .map_err(|_| "Backup generation exceeds AIDL long".to_owned())?,
            )
            .map_err(|status| format!("scheduleDestroyBackupAgent failed: {status:?}"))
    }

    #[allow(clippy::too_many_arguments)]
    fn agent_created(
        &self,
        connection_generation: u64,
        requested_user_id: u32,
        package_name: &str,
        caller_pid: i32,
        caller_uid: u32,
        agent: SpIBinder,
    ) {
        let user = match self.inner.users.handle_incoming_user(
            caller_pid,
            caller_uid,
            i32::try_from(requested_user_id).unwrap_or(i32::MAX),
            false,
            IncomingUserMode::FullOnly,
            "backupAgentCreated",
            package_name,
        ) {
            Ok(user) => user,
            Err(message) => {
                log::warn!("Rejected backupAgentCreated user: {message}");
                return;
            }
        };
        let Ok(target_user_id) = u32::try_from(user) else {
            return;
        };
        let Some(record) = self.inner.processes.route_backup_agent_created(
            connection_generation,
            target_user_id,
            package_name,
            caller_pid,
            caller_uid,
        ) else {
            return;
        };
        if self.package_record_is_current(&record).ok() != Some(true) {
            return;
        }
        let _identity = BinderCallingIdentity::clear();
        record.connection_callback.agent_created(
            connection_generation,
            target_user_id,
            package_name,
            agent,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn agent_create_failed(
        &self,
        connection_generation: u64,
        requested_user_id: u32,
        package_name: &str,
        caller_pid: i32,
        caller_uid: u32,
        detail: String,
    ) {
        let Ok(user) = self.inner.users.handle_incoming_user(
            caller_pid,
            caller_uid,
            i32::try_from(requested_user_id).unwrap_or(i32::MAX),
            false,
            IncomingUserMode::FullOnly,
            "backupAgentCreated",
            package_name,
        ) else {
            return;
        };
        let Ok(target_user_id) = u32::try_from(user) else {
            return;
        };
        let Some(record) = self.inner.processes.route_backup_agent_created(
            connection_generation,
            target_user_id,
            package_name,
            caller_pid,
            caller_uid,
        ) else {
            return;
        };
        if self.package_record_is_current(&record).ok() != Some(true) {
            return;
        }
        let _identity = BinderCallingIdentity::clear();
        record.connection_callback.agent_create_failed(
            connection_generation,
            target_user_id,
            package_name,
            detail,
        );
    }

    fn resolve_package(
        &self,
        package_name: &str,
        target_user_id: u32,
        instantiated_user_id: u32,
        expected_package_generation: Option<u64>,
    ) -> Result<Option<PackageBackupAgentProcessStartProjection>, String> {
        self.inner
            .package
            .resolve_backup_agent_process_start(&BackupAgentProcessStartQuery {
                package_name: package_name.to_owned(),
                target_user_id,
                instantiated_user_id,
                expected_package_generation,
            })
    }

    fn resolve_singleton_package(
        &self,
        package_name: &str,
        target_user_id: u32,
        expected_package_generation: Option<u64>,
    ) -> Result<BackupAgentSingletonPackageProjection, String> {
        self.inner.package.resolve_backup_agent_singleton_package(
            &BackupAgentSingletonPackageQuery {
                package_name: package_name.to_owned(),
                target_user_id,
                expected_package_generation,
            },
        )
    }

    fn package_record_is_current(&self, record: &BackupRecordSnapshot) -> Result<bool, String> {
        let singleton_projection = self.resolve_singleton_package(
            record.package_name(),
            record.target_user_id(),
            Some(record.package.package_generation),
        )?;
        if singleton_projection.instantiated_user_id != record.instantiated_user_id()
            || singleton_projection
                .configured_system_ui_service_component
                .as_ref()
                .map(|component| component.flatten_to_string())
                != record.package.configured_system_ui_service_component
            || singleton_decision(&singleton_projection) != record.platform_or_system_ui_singleton
        {
            return Ok(false);
        }
        let projection = self.resolve_package(
            record.package_name(),
            record.target_user_id(),
            record.instantiated_user_id(),
            Some(record.package.package_generation),
        )?;
        let Some(projection) = projection else {
            return Ok(false);
        };
        validate_singleton_process_projection(&singleton_projection, &projection)?;
        let process_start = self
            .inner
            .package
            .backup_agent_process_start_spec(&projection)?;
        validate_process_start_projection(&projection, &process_start)?;
        Ok(
            backup_record_package_facts(&singleton_projection, &projection, process_start)
                == record.package,
        )
    }
}

impl BackupRecordProcessLifecycleSource for ActivityManagerBackupRecordAuthority {
    fn schedule_create_backup_agent(&self, record: BackupRecordSnapshot, process: ProcessSnapshot) {
        if let Err(message) = self.post_event(BackupRecordEvent::Create { record, process }) {
            log::error!("{message}");
        }
    }

    fn backup_agent_process_disconnected(
        &self,
        record: BackupRecordSnapshot,
        _process: ProcessSnapshot,
    ) {
        if let Err(message) = self.post_event(BackupRecordEvent::Disconnected { record }) {
            log::error!("{message}");
        }
    }
}

fn reject_disabled_agent(
    projection: &PackageBackupAgentProcessStartProjection,
) -> Result<(), String> {
    if matches!(
        projection.backup_agent_component_enabled_state,
        Some(
            COMPONENT_ENABLED_STATE_DISABLED
                | COMPONENT_ENABLED_STATE_DISABLED_USER
                | COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED
        )
    ) {
        return Err(format!(
            "Backup agent component for {} is disabled",
            projection.process.package_name
        ));
    }
    Ok(())
}

fn validate_singleton_process_projection(
    singleton: &BackupAgentSingletonPackageProjection,
    process: &PackageBackupAgentProcessStartProjection,
) -> Result<(), String> {
    if singleton.package_generation == 0
        || singleton.package_generation != process.package_generation
        || singleton.package_name != process.process.package_name
        || singleton.target_user_id != process.target_user_id
        || singleton.instantiated_user_id != process.instantiated_user_id
    {
        return Err(
            "Package singleton and BackupAgent process projections are not one generation"
                .to_owned(),
        );
    }
    Ok(())
}

fn validate_process_start_projection(
    projection: &PackageBackupAgentProcessStartProjection,
    spec: &crate::native_activity_manager_runtime::process::ProcessStartSpec,
) -> Result<(), String> {
    let process = &projection.process;
    if spec.key.process_name != process.process_name
        || spec.key.uid != process.uid
        || spec.start_uid != process.uid
        || spec.package_uid != process.uid
        || spec.package_name != process.package_name
        || spec.memory_safety_package_name != process.package_name
        || spec.memory_safety_uid != process.uid
        || spec.runtime_path != process.runtime_path
        || spec.user_id != process.user_id
        || spec.target_sdk_version != process.target_sdk_version
        || spec.se_info != process.se_info
        || spec.debuggable != process.debuggable
        || spec.profileable_from_shell != process.profileable_from_shell
        || spec.system_app != process.system_app
        || spec.gwp_asan_mode != process.gwp_asan_mode
        || spec.memtag_mode != process.memtag_mode
        || spec.allows_native_heap_pointer_tagging != process.allows_native_heap_pointer_tagging
        || spec.target_instruction_set != process.target_instruction_set
        || spec.native_heap_zero_initialized != process.native_heap_zero_initialized
        || spec.denied_permissions != process.denied_permissions
        || spec.persistent != process.persistent
        || spec.isolated
        || spec.sdk_sandbox
    {
        return Err("Package returned a mismatched BackupAgent ProcessStartSpec".to_owned());
    }
    Ok(())
}

fn backup_record_package_facts(
    singleton: &BackupAgentSingletonPackageProjection,
    projection: &PackageBackupAgentProcessStartProjection,
    process_start: crate::native_activity_manager_runtime::process::ProcessStartSpec,
) -> BackupRecordPackageFacts {
    BackupRecordPackageFacts {
        package_generation: projection.package_generation,
        target_user_id: projection.target_user_id,
        instantiated_user_id: projection.instantiated_user_id,
        configured_system_ui_service_component: singleton
            .configured_system_ui_service_component
            .as_ref()
            .map(|component| component.flatten_to_string()),
        app_id: projection.app_id,
        shared_user_name: projection.shared_user_name.clone(),
        allow_backup: projection.allow_backup,
        backup_agent_name: projection.backup_agent_name.clone(),
        backup_agent_component_enabled_state: projection.backup_agent_component_enabled_state,
        application_enabled_state: projection.application_enabled_state,
        application_manifest_enabled: projection.application_manifest_enabled,
        application_effective_enabled: projection.application_effective_enabled,
        installed: projection.installed,
        hidden: projection.hidden,
        stopped: projection.stopped,
        instant_app: projection.instant_app,
        suspended: projection.suspended,
        virtual_preload: projection.virtual_preload,
        direct_boot_aware: projection.direct_boot_aware,
        process_start,
    }
}

fn singleton_decision(projection: &BackupAgentSingletonPackageProjection) -> bool {
    projection.package_name == PLATFORM_PACKAGE_NAME
        || projection
            .configured_system_ui_service_component
            .as_ref()
            .map(|component| component.package_name() == projection.package_name)
            .unwrap_or(false)
}

#[allow(clippy::too_many_arguments)]
fn agent_package_facts(
    projection: &PackageBackupAgentProcessStartProjection,
    singleton: bool,
    target_user_running: bool,
    target_user_unlocked: bool,
    device_encrypted_storage_ready: bool,
    credential_encrypted_storage_ready: bool,
    backup_policy: &AgentPackageFacts,
) -> AgentPackageFacts {
    AgentPackageFacts {
        package_name: projection.process.package_name.clone(),
        process_name: projection.process.process_name.clone(),
        package_uid: projection.process.uid,
        target_user_id: i32::try_from(projection.target_user_id).unwrap_or(i32::MAX),
        instantiated_user_id: i32::try_from(projection.instantiated_user_id).unwrap_or(i32::MAX),
        backup_agent_name: projection.backup_agent_name.clone(),
        se_info: projection.process.se_info.clone(),
        component_enabled: !matches!(
            projection.backup_agent_component_enabled_state,
            Some(
                COMPONENT_ENABLED_STATE_DISABLED
                    | COMPONENT_ENABLED_STATE_DISABLED_USER
                    | COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED
            )
        ),
        shared_uid: projection.has_shared_uid(),
        direct_boot_aware: projection.direct_boot_aware,
        platform_or_system_ui_singleton: singleton,
        target_user_running,
        target_user_unlocked,
        device_encrypted_storage_ready,
        credential_encrypted_storage_ready,
        process_isolated: false,
        sdk_sandbox: false,
        core_uid: projection.app_id < FIRST_APPLICATION_UID,
        kill_after_backup: backup_policy.kill_after_backup,
        kill_after_restore: backup_policy.kill_after_restore,
        allow_clear_user_data: backup_policy.allow_clear_user_data,
        allow_clear_user_data_on_failed_restore: backup_policy
            .allow_clear_user_data_on_failed_restore,
    }
}

fn backup_agent_bind_request(
    record: &BackupRecordSnapshot,
) -> Result<NativeBackupAgentBindRequest, String> {
    Ok(NativeBackupAgentBindRequest {
        connectionGeneration: i64::try_from(record.connection_generation)
            .map_err(|_| "Backup connection generation exceeds AIDL long".to_owned())?,
        targetUserId: i32::try_from(record.target_user_id())
            .map_err(|_| "Backup target user exceeds AIDL int".to_owned())?,
        instantiatedUserId: i32::try_from(record.instantiated_user_id())
            .map_err(|_| "Backup instantiated user exceeds AIDL int".to_owned())?,
        packageName: record.package_name().to_owned(),
        processName: record.package.process_start.key.process_name.clone(),
        packageUid: i32::try_from(record.package_uid())
            .map_err(|_| "Backup package UID exceeds AIDL int".to_owned())?,
        backupAgentName: record.package.backup_agent_name.clone(),
        seInfo: record.package.process_start.se_info.clone(),
        backupMode: record.backup_mode,
        backupDestination: record.backup_destination,
        restrictedModeIfNewProcess: record.restricted_mode_if_new_process,
        platformOrSystemUiSingleton: record.platform_or_system_ui_singleton,
        sharedUid: record.package.shared_user_name.is_some(),
        directBootAware: record.package.direct_boot_aware,
        targetUserRunning: record.target_user_running,
        targetUserUnlocked: record.target_user_unlocked,
        deviceEncryptedStorageReady: record.device_encrypted_storage_ready,
        credentialEncryptedStorageReady: record.credential_encrypted_storage_ready,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestPackageMutation;

    impl BackupAgentPackageMutationSource for TestPackageMutation {
        fn clear_stopped_for_backup(
            &self,
            _package_name: &str,
            _user_id: u32,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    struct TestStorage;

    impl BackupAgentStorageSource for TestStorage {
        fn agent_storage_ready(&self, _target_user_id: u32) -> Result<(bool, bool), String> {
            Ok((true, true))
        }
    }

    struct TestJobs;

    impl BackupJobSchedulerInternalSource for TestJobs {
        fn add_backing_up_uid(&self, _uid: u32) {}

        fn remove_backing_up_uid(&self, _uid: u32) {}

        fn clear_all_backing_up_uids(&self) {}
    }

    #[test]
    fn backup_late_owner_attachments_are_independent_and_exactly_once() {
        let package = BackupPackageMutationAttachment::new();
        let storage = BackupStorageAttachment::new();
        let jobs = BackupJobSchedulerAttachment::new();

        assert!(package.source().err().unwrap().contains("not attached"));
        assert!(storage.source().err().unwrap().contains("not attached"));
        assert!(jobs.source().err().unwrap().contains("not attached"));

        package.attach(Arc::new(TestPackageMutation)).unwrap();
        package.ensure_attached().unwrap();
        assert!(storage.source().err().unwrap().contains("not attached"));
        assert!(jobs.source().err().unwrap().contains("not attached"));

        storage.attach(Arc::new(TestStorage)).unwrap();
        storage.ensure_attached().unwrap();
        assert!(jobs.source().err().unwrap().contains("not attached"));

        jobs.attach(Arc::new(TestJobs)).unwrap();
        jobs.ensure_attached().unwrap();

        assert!(package
            .attach(Arc::new(TestPackageMutation))
            .unwrap_err()
            .contains("already attached"));
        assert!(storage
            .attach(Arc::new(TestStorage))
            .unwrap_err()
            .contains("already attached"));
        assert!(jobs
            .attach(Arc::new(TestJobs))
            .unwrap_err()
            .contains("already attached"));
    }
}
