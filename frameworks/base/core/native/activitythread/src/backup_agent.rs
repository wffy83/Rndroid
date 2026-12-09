// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Canonical ActivityThread endpoint for API-34 BackupAgent lifecycle and Binder calls.
//!
//! This module deliberately owns only the application-process half of the existing
//! `IApplicationThread` lifecycle.  AMS remains the `BackupRecord`/connection-generation
//! authority, Package remains the loaded-package/context/image-fact authority, and Backup owns
//! operation tokens, timeouts, cancellation, and result precedence.  The one local map below is
//! the same `(target user, package)` ActivityThread agent lifetime map represented by
//! `mBackupAgentsByUser`; it is not a second process or Backup registry.

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

use super::{
    arc_data_ptr_eq, illegal_state, lock_unpoisoned, ActivityThreadEvent, BindApplicationData,
    NativeApplicationContext,
};
use super::loaded_package::{
    LoadedPackageIdentity, LoadedPackageRegistry, ProcessLoadedPackage,
};
use super::native_image::{
    invoke_domain_v1, DomainDecoder, DomainEncoder, FfiDomainDispatchV1, NativeAppImageComponent,
};
use binder::{BinderFeatures, Interface, ParcelFileDescriptor, Strong};
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::INativeBackupAgent::{
    BnNativeBackupAgent, INativeBackupAgent,
};
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::INativeBackupAgentConnectionCallback::INativeBackupAgentConnectionCallback;
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::INativeBackupAgentOperationCallback::INativeBackupAgentOperationCallback;
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::NativeBackupAgentBindRequest::NativeBackupAgentBindRequest as WireBackupAgentBindRequest;
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::NativeBackupAgentFullBackupRequest::NativeBackupAgentFullBackupRequest as WireFullBackupRequest;
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::NativeBackupAgentKeyValueBackupRequest::NativeBackupAgentKeyValueBackupRequest as WireKeyValueBackupRequest;
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::NativeBackupAgentMeasureFullBackupRequest::NativeBackupAgentMeasureFullBackupRequest as WireMeasureFullBackupRequest;
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::NativeBackupAgentQuotaExceededRequest::NativeBackupAgentQuotaExceededRequest as WireQuotaExceededRequest;
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::NativeBackupAgentRestoreFileRequest::NativeBackupAgentRestoreFileRequest as WireRestoreFileRequest;
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::NativeBackupAgentRestoreFinishedRequest::NativeBackupAgentRestoreFinishedRequest as WireRestoreFinishedRequest;
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::NativeBackupAgentRestoreRequest::NativeBackupAgentRestoreRequest as WireRestoreRequest;
use crate::native_backup_agent_framework::{
    duplicate_backup_agent_descriptor, ActivityThreadBackupAgentRuntime,
    ActivityThreadMainScheduler, AgentBackupDestination, AgentBindSpec, AgentFullBackupCall,
    AgentKeyValueBackupCall, AgentKeyValueRestoreCall, AgentMeasureFullBackupCall,
    AgentOperationMode, AgentPackageFacts, AgentQuotaExceededCall, AgentRestoreFileCall,
    AgentRestoreFinishedCall,
    BackupAgentCallingIdentity, BackupAgentConnectionCallback, BackupAgentOperationCallback,
    BackupAgentProcessFailure, BackupAgentProcessIdentity, BackupAgentQueuedWork,
    BackupAgentCreationContext, NativeApplicationBackupAgent,
    NativeApplicationFullBackupOutput, NativeApplicationRestoreFileInput,
    NativeBackupAgentEndpoint, NativeBackupAgentFactory,
};
use native_binder_process::BinderTransactionContext;
use native_handler_runtime::MessageOptions;
use super::TypedHandler;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

const BACKUP_AGENT_IMAGE_INTERFACE_ABI_V1: u32 = 1;
const BACKUP_AGENT_IMAGE_DOMAIN_V1: u64 = 0x4241_434b_5550_4147;
const BACKUP_STATUS_OK: i32 = 0;
const BACKUP_ON_CREATE: u32 = 1;
const BACKUP_ON_BACKUP: u32 = 2;
const BACKUP_ON_FULL_BACKUP: u32 = 3;
const BACKUP_ON_QUOTA_EXCEEDED: u32 = 4;
const BACKUP_ON_RESTORE: u32 = 5;
const BACKUP_ON_RESTORE_FILE: u32 = 6;
const BACKUP_ON_RESTORE_FINISHED: u32 = 7;
const BACKUP_ON_DESTROY: u32 = 8;

/// Complete V1 C operation carrier for a BackupAgent projection.
///
/// Backup uses this image as API-34 uses the `LoadedApk` class loader: it directly constructs the
/// declared agent. This marker does not represent or claim an `AppComponentFactory` hook.
#[repr(C)]
pub(crate) struct NativeBackupAgentImageOperationsV1 {
    pub struct_size: u32,
    pub reserved: u32,
    pub domain: u64,
    pub dispatch: Option<FfiDomainDispatchV1>,
}

fn validate_backup_agent_component(
    component: &NativeAppImageComponent,
) -> Result<FfiDomainDispatchV1, String> {
    let expected_size = std::mem::size_of::<NativeBackupAgentImageOperationsV1>();
    if component.interface_abi_version() != BACKUP_AGENT_IMAGE_INTERFACE_ABI_V1
        || component.interface_struct_size() as usize != expected_size
    {
        return Err(format!(
            "Native BackupAgent component interface is ABI {}/{}, expected {}/{}",
            component.interface_abi_version(),
            component.interface_struct_size(),
            BACKUP_AGENT_IMAGE_INTERFACE_ABI_V1,
            expected_size
        ));
    }
    let operations = component.operations().as_ptr();
    if (operations as usize) % std::mem::align_of::<NativeBackupAgentImageOperationsV1>() != 0 {
        return Err("Native BackupAgent component operations are misaligned".to_owned());
    }
    let operations = unsafe { &*operations.cast::<NativeBackupAgentImageOperationsV1>() };
    if operations.struct_size as usize != expected_size
        || operations.reserved != 0
        || operations.domain != BACKUP_AGENT_IMAGE_DOMAIN_V1
        || operations.dispatch.is_none()
    {
        return Err("Native BackupAgent component operations failed V1 validation".to_owned());
    }
    let dispatch = operations.dispatch.expect("validated BackupAgent dispatch");
    if !component.callback_owned_by_image(dispatch as *const () as *const c_void) {
        return Err(
            "Native BackupAgent dispatch is not owned by its verified application image".to_owned(),
        );
    }
    Ok(dispatch)
}

/// Backup owner projected from one exact `LoadedPackage` image component.
struct NativeImageBackupAgent {
    // Generic image RAII remains the sole memory owner. `on_destroy` is an Android lifecycle call;
    // the image destroy callback separately releases the object allocation exactly once on Drop.
    component: NativeAppImageComponent,
    dispatch: FfiDomainDispatchV1,
}

// The projected agent is required to implement `Send`, and the generic host retains its DSO with
// an atomic component reference until Drop. AgentEntry supplies the sole call mutex.
unsafe impl Send for NativeImageBackupAgent {}

impl NativeImageBackupAgent {
    fn new(component: NativeAppImageComponent) -> Result<Self, String> {
        let dispatch = validate_backup_agent_component(&component)?;
        Ok(Self {
            component,
            dispatch,
        })
    }

    fn call(&mut self, operation: u32, payload: &[u8], handles: &[i32]) -> Result<Vec<u8>, String> {
        let result = invoke_domain_v1(
            self.component.instance(),
            |instance, request, response| Ok::<_, String>(unsafe {
                (self.dispatch)(instance, request, response)
            }),
            operation,
            payload,
            handles,
            std::ptr::null_mut(),
            None,
        )?;
        if result.status != BACKUP_STATUS_OK {
            if !result.payload.is_empty() {
                return Err("Native BackupAgent returned payload on an error path".to_owned());
            }
            return Err(if result.error.is_empty() {
                format!(
                    "Native BackupAgent operation {operation} failed with status {}",
                    result.status
                )
            } else {
                result.error
            });
        }
        if !result.handles.is_empty() {
            for fd in result.handles {
                if fd >= 0 {
                    drop(unsafe { OwnedFd::from_raw_fd(fd) });
                }
            }
            return Err("Native BackupAgent returned descriptors".to_owned());
        }
        Ok(result.payload)
    }

    fn call_empty(
        &mut self,
        operation: u32,
        payload: &[u8],
        handles: &[i32],
    ) -> Result<(), String> {
        if self.call(operation, payload, handles)?.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "Native BackupAgent operation {operation} returned unexpected payload"
            ))
        }
    }
}

impl NativeApplicationBackupAgent for NativeImageBackupAgent {
    fn on_create(&mut self, context: &BackupAgentCreationContext) -> Result<(), String> {
        let mut encoder = DomainEncoder::new();
        encoder.string(&context.package_name)?;
        encoder.string(&context.process_name)?;
        encoder.u32(context.package_uid)?;
        encoder.i32(context.target_user_id)?;
        encoder.i32(context.instantiated_user_id)?;
        encoder.i32(context.mode.application_thread_mode())?;
        encoder.u32(match context.destination {
            AgentBackupDestination::Cloud => 0,
            AgentBackupDestination::DeviceTransfer => 1,
        })?;
        encoder.bool(context.restricted_backup_mode)?;
        self.call_empty(BACKUP_ON_CREATE, &encoder.finish(), &[])
    }

    fn on_backup(
        &mut self,
        old_state: &ParcelFileDescriptor,
        data: &ParcelFileDescriptor,
        new_state: &ParcelFileDescriptor,
        quota_bytes: i64,
        transport_flags: i32,
    ) -> Result<(), String> {
        let mut encoder = DomainEncoder::new();
        encoder.i64(quota_bytes)?;
        encoder.i32(transport_flags)?;
        self.call_empty(
            BACKUP_ON_BACKUP,
            &encoder.finish(),
            &[
                old_state.as_ref().as_raw_fd(),
                data.as_ref().as_raw_fd(),
                new_state.as_ref().as_raw_fd(),
            ],
        )
    }

    fn on_full_backup(
        &mut self,
        output: &mut NativeApplicationFullBackupOutput<'_>,
    ) -> Result<(), String> {
        let mut encoder = DomainEncoder::new();
        let mut handles = Vec::new();
        if let Some(data) = output.data() {
            encoder.u32(0)?;
            handles.push(data.as_ref().as_raw_fd());
        } else {
            encoder.u32(1)?;
        }
        encoder.i64(output.quota_bytes())?;
        encoder.i32(output.transport_flags())?;
        let payload = self.call(BACKUP_ON_FULL_BACKUP, &encoder.finish(), &handles)?;
        if output.data().is_some() {
            if payload.is_empty() {
                Ok(())
            } else {
                Err("Native BackupAgent full-backup stream returned a measurement".to_owned())
            }
        } else {
            let mut decoder = DomainDecoder::new(&payload)?;
            let measured = decoder.i64()?;
            decoder.finish()?;
            output.add_measurement_size(measured)
        }
    }

    fn on_quota_exceeded(
        &mut self,
        backup_data_bytes: i64,
        quota_bytes: i64,
    ) -> Result<(), String> {
        let mut encoder = DomainEncoder::new();
        encoder.i64(backup_data_bytes)?;
        encoder.i64(quota_bytes)?;
        self.call_empty(BACKUP_ON_QUOTA_EXCEEDED, &encoder.finish(), &[])
    }

    fn on_restore(
        &mut self,
        data: &ParcelFileDescriptor,
        source_version_code: u64,
        new_state: &ParcelFileDescriptor,
        excluded_keys: &[String],
    ) -> Result<(), String> {
        let mut encoder = DomainEncoder::new();
        encoder.u64(source_version_code)?;
        encoder.count(excluded_keys.len())?;
        for key in excluded_keys {
            encoder.string(key)?;
        }
        self.call_empty(
            BACKUP_ON_RESTORE,
            &encoder.finish(),
            &[data.as_ref().as_raw_fd(), new_state.as_ref().as_raw_fd()],
        )
    }

    fn on_restore_file(
        &mut self,
        input: NativeApplicationRestoreFileInput<'_>,
    ) -> Result<(), String> {
        let mut encoder = DomainEncoder::new();
        encoder.u64(input.size)?;
        encoder.i32(input.file_type)?;
        encoder.string(input.domain)?;
        encoder.string(input.path)?;
        encoder.u64(input.mode)?;
        encoder.u64(input.modified_time_seconds)?;
        self.call_empty(
            BACKUP_ON_RESTORE_FILE,
            &encoder.finish(),
            &[input.data.as_ref().as_raw_fd()],
        )
    }

    fn on_restore_finished(&mut self) -> Result<(), String> {
        self.call_empty(BACKUP_ON_RESTORE_FINISHED, &[], &[])
    }

    fn on_destroy(&mut self) -> Result<(), String> {
        self.call_empty(BACKUP_ON_DESTROY, &[], &[])
    }
}

/// Per-entry Backup constructor. It owns no cache and has no AppComponentFactory semantics.
struct NativeAppImageBackupAgentFactory {
    loaded: Arc<ProcessLoadedPackage>,
}

impl NativeAppImageBackupAgentFactory {
    fn new(loaded: Arc<ProcessLoadedPackage>) -> Self {
        Self { loaded }
    }
}

impl NativeBackupAgentFactory for NativeAppImageBackupAgentFactory {
    fn instantiate(
        &self,
        context: &BackupAgentCreationContext,
        declared_agent_name: Option<&str>,
    ) -> Result<Box<dyn NativeApplicationBackupAgent>, String> {
        let facts = self.loaded.facts();
        let instantiated_user_id = u32::try_from(context.instantiated_user_id)
            .map_err(|_| "BackupAgent image lookup user is negative".to_owned())?;
        if facts.package_name != context.package_name
            || facts.uid != context.package_uid
            || facts.user_id != instantiated_user_id
        {
            return Err(
                "BackupAgent constructor does not match its generation-bound LoadedPackage"
                    .to_owned(),
            );
        }
        let image = self
            .loaded
            .image()
            .map_err(|error| format!("BackupAgent Native image lookup: {error}"))?;
        let image_identity = image.identity();
        if image_identity.package_name != context.package_name
            || image_identity.user_id != instantiated_user_id
            || image_identity.uid != context.package_uid
            || image_identity.package_generation != facts.package_generation
        {
            return Err(
                "BackupAgent LoadedPackage retained a mismatched Native image identity".to_owned(),
            );
        }
        let component = image
            .instantiate_backup_agent(declared_agent_name)
            .map_err(|error| {
                format!(
                    "Unable to instantiate BackupAgent for {} from its Native image: {error}",
                    context.package_name
                )
            })?;
        NativeImageBackupAgent::new(component)
            .map(|agent| Box::new(agent) as Box<dyn NativeApplicationBackupAgent>)
    }
}

/// Immutable request copied from the frozen Backup-agent AIDL carrier before it crosses from the
/// Binder pool to ActivityThread main.  It intentionally contains only facts AMS actually sends;
/// missing Package, LoadedApk, start-sequence, and generation data must be supplied by their
/// real owners rather than invented here.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeBackupAgentScheduleRequest {
    pub connection_generation: u64,
    pub target_user_id: i32,
    pub instantiated_user_id: i32,
    pub package_name: String,
    pub process_name: String,
    pub package_uid: u32,
    pub backup_agent_name: Option<String>,
    pub se_info: String,
    pub mode: AgentOperationMode,
    pub destination: AgentBackupDestination,
    /// The request's API-34 mode rule, not the process's actual restricted bind fact.
    pub restricted_mode_if_new_process: bool,
    pub platform_or_system_ui_singleton: bool,
    pub shared_uid: bool,
    pub direct_boot_aware: bool,
    pub target_user_running: bool,
    pub target_user_unlocked: bool,
    pub device_encrypted_storage_ready: bool,
    pub credential_encrypted_storage_ready: bool,
}

impl NativeBackupAgentScheduleRequest {
    pub(crate) fn from_wire(request: &WireBackupAgentBindRequest) -> Result<Self, String> {
        let connection_generation = positive_wire_long(
            request.r#connectionGeneration,
            "Backup agent connection generation",
        )?;
        if request.r#targetUserId < 0 || request.r#instantiatedUserId < 0 {
            return Err("Backup agent target or instantiated user is negative".to_owned());
        }
        let package_uid = u32::try_from(request.r#packageUid)
            .map_err(|_| "Backup agent package UID is negative".to_owned())?;
        let mode = match request.r#backupMode {
            0 => AgentOperationMode::KeyValueBackup,
            1 => AgentOperationMode::FullBackup,
            2 => AgentOperationMode::KeyValueRestore,
            3 => AgentOperationMode::FullRestore,
            value => return Err(format!("unknown Backup agent mode {value}")),
        };
        let destination = match request.r#backupDestination {
            0 => AgentBackupDestination::Cloud,
            1 => AgentBackupDestination::DeviceTransfer,
            value => return Err(format!("unknown Backup agent destination {value}")),
        };
        if request.r#packageName.is_empty()
            || request.r#processName.is_empty()
            || request.r#seInfo.is_empty()
        {
            return Err("Backup agent package/process/SELinux identity is empty".to_owned());
        }
        if matches!(request.r#backupAgentName.as_ref(), Some(name) if name.is_empty()) {
            return Err("Backup agent declared class name is empty".to_owned());
        }
        if request.r#restrictedModeIfNewProcess != mode.restricted_if_new_process() {
            return Err(
                "Backup agent restricted-if-new-process carrier disagrees with its mode".to_owned(),
            );
        }
        Ok(Self {
            connection_generation,
            target_user_id: request.r#targetUserId,
            instantiated_user_id: request.r#instantiatedUserId,
            package_name: request.r#packageName.clone(),
            process_name: request.r#processName.clone(),
            package_uid,
            backup_agent_name: request.r#backupAgentName.clone(),
            se_info: request.r#seInfo.clone(),
            mode,
            destination,
            restricted_mode_if_new_process: request.r#restrictedModeIfNewProcess,
            platform_or_system_ui_singleton: request.r#platformOrSystemUiSingleton,
            shared_uid: request.r#sharedUid,
            direct_boot_aware: request.r#directBootAware,
            target_user_running: request.r#targetUserRunning,
            target_user_unlocked: request.r#targetUserUnlocked,
            device_encrypted_storage_ready: request.r#deviceEncryptedStorageReady,
            credential_encrypted_storage_ready: request.r#credentialEncryptedStorageReady,
        })
    }

    fn validate_against_package(&self, facts: &AgentPackageFacts) -> Result<(), String> {
        facts.validate_for_agent(self.target_user_id)?;
        let matches = facts.package_name == self.package_name
            && facts.process_name == self.process_name
            && facts.package_uid == self.package_uid
            && facts.target_user_id == self.target_user_id
            && facts.instantiated_user_id == self.instantiated_user_id
            && facts.backup_agent_name == self.backup_agent_name
            && facts.se_info == self.se_info
            && facts.platform_or_system_ui_singleton == self.platform_or_system_ui_singleton
            && facts.shared_uid == self.shared_uid
            && facts.direct_boot_aware == self.direct_boot_aware
            && facts.target_user_running == self.target_user_running
            && facts.target_user_unlocked == self.target_user_unlocked
            && facts.device_encrypted_storage_ready == self.device_encrypted_storage_ready
            && facts.credential_encrypted_storage_ready == self.credential_encrypted_storage_ready;
        if !matches {
            return Err(
                "AMS Backup-agent request does not match current Package backup facts".to_owned(),
            );
        }
        Ok(())
    }

    fn bind_spec(&self, facts: AgentPackageFacts) -> Result<AgentBindSpec, String> {
        self.validate_against_package(&facts)?;
        let spec = AgentBindSpec {
            connection_generation: self.connection_generation,
            package: facts,
            mode: self.mode,
            destination: self.destination,
        };
        spec.validate()?;
        Ok(spec)
    }
}

/// Current Package/Process projection for the one already-bound application process.
///
/// Package supplies every entry because ActivityThread cannot derive shared-UID package membership
/// or package generations from a request.  The projection is checked against the real
/// `bindApplication` fact before a BackupAgent can be created.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeBackupAgentProcessProjection {
    pub process_name: String,
    pub uid: u32,
    pub instantiated_user_id: i32,
    pub package_generations: BTreeMap<String, u64>,
    pub isolated: bool,
    pub sdk_sandbox: bool,
}

impl NativeBackupAgentProcessProjection {
    fn validate_bound(&self, bound: &BindApplicationData) -> Result<(), String> {
        let bound_user = i32::try_from(bound.user_id)
            .map_err(|_| "bound application user exceeds Backup agent wire range".to_owned())?;
        if self.process_name != bound.process_name
            || self.uid != bound.uid
            || self.instantiated_user_id != bound_user
            || self.isolated != bound.isolated
            || self.sdk_sandbox != bound.sdk_sandbox
        {
            return Err(
                "Package Backup-agent process projection does not match bindApplication".to_owned(),
            );
        }
        if self.package_generations.is_empty()
            || self.package_generations.get(&bound.package_name).copied()
                != Some(bound.storage.package_generation)
            || self
                .package_generations
                .iter()
                .any(|(package, generation)| package.is_empty() || *generation == 0)
        {
            return Err(
                "Package Backup-agent process projection has stale package generations".to_owned(),
            );
        }
        Ok(())
    }

    fn validate_request(&self, request: &NativeBackupAgentScheduleRequest) -> Result<u64, String> {
        let generation = self
            .package_generations
            .get(&request.package_name)
            .copied()
            .ok_or_else(|| {
                format!(
                    "Backup package {} is not a current member of process {}",
                    request.package_name, self.process_name
                )
            })?;
        if generation == 0
            || self.process_name != request.process_name
            || self.uid != request.package_uid
            || self.instantiated_user_id != request.instantiated_user_id
            || self.isolated
            || self.sdk_sandbox
        {
            return Err(
                "Backup agent request does not match the current Package process projection"
                    .to_owned(),
            );
        }
        Ok(generation)
    }

    fn app_host_identity(&self, restricted_backup_mode: bool) -> BackupAgentProcessIdentity {
        BackupAgentProcessIdentity {
            process_name: self.process_name.clone(),
            uid: self.uid,
            instantiated_user_id: self.instantiated_user_id,
            package_names: self
                .package_generations
                .keys()
                .cloned()
                .collect::<BTreeSet<_>>(),
            isolated: self.isolated,
            sdk_sandbox: self.sdk_sandbox,
            restricted_backup_mode,
        }
    }
}

/// Package/LoadedApk result for one target package in the already-bound process.
///
/// `context` must be the current generation's real LoadedPackage context. Component construction
/// is deliberately absent: ActivityThread resolves this receipt against its sole registry and
/// projects Backup from that entry's image handle.
#[derive(Clone)]
pub struct NativeBackupAgentLoadedPackage {
    pub facts: AgentPackageFacts,
    pub package_generation: u64,
    pub context: NativeApplicationContext,
}

impl NativeBackupAgentLoadedPackage {
    fn validate(
        &self,
        request: &NativeBackupAgentScheduleRequest,
        projected_generation: u64,
    ) -> Result<AgentBindSpec, String> {
        if self.package_generation == 0 || self.package_generation != projected_generation {
            return Err("Loaded Backup-agent package generation is stale".to_owned());
        }
        let storage = self.context.storage_snapshot()?;
        let instantiated_user = u32::try_from(request.instantiated_user_id).map_err(|_| {
            "Backup agent instantiated user cannot be represented by LoadedApk".to_owned()
        })?;
        if storage.package_name != request.package_name
            || storage.uid != request.package_uid
            || storage.user_id != instantiated_user
            || storage.package_generation != self.package_generation
            || !storage.app_data_allowed
            || !storage.credential_encrypted_storage_unlocked
            || !storage.credential_protected_data_prepared
        {
            return Err(
                "Loaded Backup-agent context does not match current Package/AppData facts"
                    .to_owned(),
            );
        }
        request.bind_spec(self.facts.clone())
    }
}

/// Mandatory cross-owner input to the ActivityThread backup-agent lifecycle.
///
/// These methods are called on the same ActivityThread main Handler that processes the canonical
/// `scheduleCreateBackupAgent`; implementations must return the real Package/LoadedApk facts or
/// fail. No component factory, shared-UID guess, or backup-specific package cache exists here.
pub trait NativeBackupAgentPackageAuthority: Send + Sync + 'static {
    fn project_backup_agent_process(
        &self,
        bound: &BindApplicationData,
    ) -> Result<NativeBackupAgentProcessProjection, String>;

    fn load_backup_agent_package(
        &self,
        bound: &BindApplicationData,
        request: &NativeBackupAgentScheduleRequest,
    ) -> Result<NativeBackupAgentLoadedPackage, String>;
}

/// Required application-process dependencies for the BackupAgent endpoint.
///
/// Each field is mandatory: Package owns current package/shared-UID facts, while the application
/// host owns queued-work, identity clearing, and fatal application failure behavior. The sole
/// ActivityThread LoadedPackage registry owns component image selection.
#[derive(Clone)]
pub struct NativeBackupAgentRuntimeDependencies {
    pub packages: Arc<dyn NativeBackupAgentPackageAuthority>,
    pub queued_work: Arc<dyn BackupAgentQueuedWork>,
    pub calling_identity: Arc<dyn BackupAgentCallingIdentity>,
    pub process_failure: Arc<dyn BackupAgentProcessFailure>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct AgentKey {
    target_user_id: i32,
    package_name: String,
}

struct AgentRoute {
    start_seq: u64,
    package_generation: u64,
    request: NativeBackupAgentScheduleRequest,
    spec: AgentBindSpec,
    runtime: Arc<ActivityThreadBackupAgentRuntime>,
    // Hold the exact registry entry (context plus image) for the life of this agent, including a
    // shared-UID package that is not the process's primary bound package.
    _loaded_package: Arc<ProcessLoadedPackage>,
    active: Arc<AtomicBool>,
    endpoint: Option<Arc<dyn NativeBackupAgentEndpoint>>,
    binder: Option<Strong<dyn INativeBackupAgent>>,
}

/// One current Package/LoadedApk resolution for a create request.  This is deliberately resolved
/// before both first creation and same-generation reuse: Java obtains the current `LoadedApk` on
/// every `handleCreateBackupAgent` message, so an old agent must not survive a Package generation
/// or policy change merely because its key is already present in the local lifetime map.
struct ResolvedAgentRoute {
    projection: NativeBackupAgentProcessProjection,
    loaded_package: Arc<ProcessLoadedPackage>,
    package_generation: u64,
    spec: AgentBindSpec,
    restricted_backup_mode: bool,
}

#[derive(Default)]
struct BackupAgentControllerState {
    bound: Option<BindApplicationData>,
    routes: BTreeMap<AgentKey, AgentRoute>,
}

/// Narrow bridge that reuses ActivityThread's one existing main Handler.
///
/// The slot is an initialization invariant, not an optional production dependency: it is filled
/// exactly once before the canonical ApplicationThread Binder is published.  Calling from main
/// runs inline so the app-host runtime's create/destroy operation preserves Handler FIFO order.
struct MainHandlerScheduler {
    handler: Mutex<Option<TypedHandler<ActivityThreadEvent>>>,
}

impl MainHandlerScheduler {
    fn new() -> Self {
        Self {
            handler: Mutex::new(None),
        }
    }

    fn attach(&self, handler: TypedHandler<ActivityThreadEvent>) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.handler);
        if slot.is_some() {
            return Err("BackupAgent main Handler was attached more than once".to_owned());
        }
        *slot = Some(handler);
        Ok(())
    }

    fn require_current(&self, operation: &str) -> Result<(), String> {
        let handler = lock_unpoisoned(&self.handler)
            .clone()
            .ok_or_else(|| "BackupAgent main Handler was not attached".to_owned())?;
        if !handler.handler().is_current_thread() {
            return Err(format!(
                "{operation} was not dispatched on ActivityThread main"
            ));
        }
        Ok(())
    }
}

impl ActivityThreadMainScheduler for MainHandlerScheduler {
    fn post(&self, task: Box<dyn FnOnce() + Send + 'static>) -> Result<(), String> {
        let handler = lock_unpoisoned(&self.handler)
            .clone()
            .ok_or_else(|| "BackupAgent main Handler was not attached".to_owned())?;
        if handler.handler().is_current_thread() {
            task();
            return Ok(());
        }
        handler
            .send(
                ActivityThreadEvent::BackupAgentTask(task),
                MessageOptions::default(),
            )
            .map_err(|error| {
                format!("ActivityThread main queue rejected BackupAgent task: {error}")
            })
    }
}

/// ActivityThread's per-process `(target user, package)` BackupAgent lifetime owner.
pub(crate) struct ActivityThreadBackupAgentController {
    start_seq: u64,
    dependencies: NativeBackupAgentRuntimeDependencies,
    loaded_packages: Arc<LoadedPackageRegistry>,
    scheduler: Arc<MainHandlerScheduler>,
    state: Mutex<BackupAgentControllerState>,
}

impl ActivityThreadBackupAgentController {
    pub(crate) fn new(
        start_seq: u64,
        dependencies: NativeBackupAgentRuntimeDependencies,
        loaded_packages: Arc<LoadedPackageRegistry>,
    ) -> Arc<Self> {
        Arc::new(Self {
            start_seq,
            dependencies,
            loaded_packages,
            scheduler: Arc::new(MainHandlerScheduler::new()),
            state: Mutex::new(BackupAgentControllerState::default()),
        })
    }

    pub(crate) fn attach_main_handler(
        &self,
        handler: TypedHandler<ActivityThreadEvent>,
    ) -> Result<(), String> {
        self.scheduler.attach(handler)
    }

    pub(crate) fn bind(&self, data: &BindApplicationData) -> Result<(), String> {
        let mut state = lock_unpoisoned(&self.state);
        if state.bound.is_some() {
            return Err("BackupAgent bind facts were installed more than once".to_owned());
        }
        state.bound = Some(data.clone());
        Ok(())
    }

    pub(crate) fn update_bound_storage(
        &self,
        storage: &super::ApplicationStorageData,
    ) -> Result<(), String> {
        let mut state = lock_unpoisoned(&self.state);
        {
            let bound = state.bound.as_ref().ok_or_else(|| {
                "BackupAgent storage update arrived before bindApplication".to_owned()
            })?;
            if storage.package_name != bound.package_name
                || storage.uid != bound.uid
                || storage.user_id != bound.user_id
            {
                return Err("BackupAgent storage update changed bound process identity".to_owned());
            }
        }
        if !state.routes.is_empty() {
            return Err(
                "LoadedApk storage changed while a BackupAgent generation remains active"
                    .to_owned(),
            );
        }
        let bound = state
            .bound
            .as_mut()
            .expect("checked BackupAgent bind facts");
        bound
            .bound_loaded_package
            .update_storage(storage)
            .map_err(|error| error.to_string())?;
        bound.storage = storage.clone();
        Ok(())
    }

    fn bound_for_create(&self) -> Result<BindApplicationData, String> {
        lock_unpoisoned(&self.state)
            .bound
            .clone()
            .ok_or_else(|| "BackupAgent create arrived before bindApplication".to_owned())
    }

    fn resolve_current_route(
        &self,
        bound: &BindApplicationData,
        request: &NativeBackupAgentScheduleRequest,
    ) -> Result<ResolvedAgentRoute, String> {
        if bound.restricted_backup_mode {
            if !request.mode.restricted_if_new_process() {
                return Err(
                    "non-full BackupAgent request cannot run in a restricted backup process"
                        .to_owned(),
                );
            }
            // AMS only sets the restricted bind fact when this very backup target caused the
            // process launch.  A same-UID package may share the process, but it must not acquire
            // an agent through another package's provider-free restricted environment.
            if request.package_name != bound.package_name {
                return Err(
                    "restricted BackupAgent request does not match the bound package".to_owned(),
                );
            }
        }
        let projection = self
            .dependencies
            .packages
            .project_backup_agent_process(bound)?;
        projection.validate_bound(bound)?;
        let package_generation = projection.validate_request(request)?;
        let loaded = self
            .dependencies
            .packages
            .load_backup_agent_package(bound, request)?;
        let spec = loaded.validate(request, package_generation)?;
        let storage = loaded.context.storage_snapshot()?;
        let instantiated_user_id = u32::try_from(request.instantiated_user_id).map_err(|_| {
            "Backup agent instantiated user cannot address LoadedPackage registry".to_owned()
        })?;
        let loaded_package = self
            .loaded_packages
            .component_package(
                &request.package_name,
                instantiated_user_id,
                LoadedPackageIdentity {
                    package_generation,
                    storage_generation: Some(storage.storage_generation),
                    uid: request.package_uid,
                },
            )
            .map_err(|error| format!("BackupAgent LoadedPackage lookup: {error}"))?;
        if loaded_package.context().storage_snapshot()? != storage
            || loaded_package.facts().package_generation != loaded.package_generation
        {
            return Err(
                "BackupAgent Package authority resolved a different LoadedPackage context"
                    .to_owned(),
            );
        }
        Ok(ResolvedAgentRoute {
            projection,
            loaded_package,
            package_generation,
            spec,
            restricted_backup_mode: bound.restricted_backup_mode,
        })
    }

    fn build_route(
        &self,
        request: NativeBackupAgentScheduleRequest,
        resolved: ResolvedAgentRoute,
    ) -> Result<AgentRoute, String> {
        let ResolvedAgentRoute {
            projection,
            loaded_package,
            package_generation,
            spec,
            restricted_backup_mode,
        } = resolved;
        let factory: Arc<dyn NativeBackupAgentFactory> = Arc::new(
            NativeAppImageBackupAgentFactory::new(loaded_package.clone()),
        );
        let runtime = ActivityThreadBackupAgentRuntime::new(
            self.scheduler.clone(),
            projection.app_host_identity(restricted_backup_mode),
            factory,
            self.dependencies.queued_work.clone(),
            self.dependencies.calling_identity.clone(),
            self.dependencies.process_failure.clone(),
        )?;
        Ok(AgentRoute {
            start_seq: self.start_seq,
            package_generation,
            request,
            spec,
            runtime,
            _loaded_package: loaded_package,
            active: Arc::new(AtomicBool::new(true)),
            endpoint: None,
            binder: None,
        })
    }

    pub(crate) fn create_on_main(
        self: &Arc<Self>,
        request: NativeBackupAgentScheduleRequest,
        callback: Strong<dyn INativeBackupAgentConnectionCallback>,
    ) {
        if let Err(error) = self.scheduler.require_current("scheduleCreateBackupAgent") {
            self.send_create_failed(&request, &callback, &error);
            return;
        }
        let key = AgentKey {
            target_user_id: request.target_user_id,
            package_name: request.package_name.clone(),
        };
        let route = match self.existing_or_create_route(&key, request.clone()) {
            Ok(route) => route,
            Err(error) => {
                self.send_create_failed(&request, &callback, &error);
                return;
            }
        };
        let bridge: Arc<dyn BackupAgentConnectionCallback> = Arc::new(WireConnectionCallback {
            controller: Arc::downgrade(self),
            key: key.clone(),
            connection_generation: route.spec.connection_generation,
            callback: callback.clone(),
        });
        if let Err(error) = route.runtime.schedule_create(route.spec.clone(), bridge) {
            self.remove_route_if_exact(&key, route.spec.connection_generation);
            self.send_create_failed(&request, &callback, &error);
        }
    }

    fn existing_or_create_route(
        self: &Arc<Self>,
        key: &AgentKey,
        request: NativeBackupAgentScheduleRequest,
    ) -> Result<ExistingRoute, String> {
        let bound = self.bound_for_create()?;
        let resolved = self.resolve_current_route(&bound, &request)?;
        let existing = {
            let state = lock_unpoisoned(&self.state);
            state.routes.get(key).map(|existing| {
                (
                    self.route_matches(
                        existing,
                        &request,
                        resolved.package_generation,
                        &resolved.spec,
                    ),
                    existing.spec.connection_generation,
                    ExistingRoute {
                        runtime: existing.runtime.clone(),
                        spec: existing.spec.clone(),
                    },
                )
            })
        };
        match existing {
            Some((true, _, existing)) => return Ok(existing),
            Some((false, existing_generation, _)) => {
                // A request for an older/newer AMS generation is never allowed to disturb the
                // live endpoint. In contrast, an exact-generation request whose current Package
                // facts changed retires that stale endpoint before reporting failure.
                if existing_generation == request.connection_generation {
                    self.retire_route_and_destroy_on_main(key, existing_generation);
                }
                return Err(
                    "BackupAgent create does not match the current generation-bound entry"
                        .to_owned(),
                );
            }
            None => {}
        }

        let request_generation = request.connection_generation;
        let route = self.build_route(request, resolved)?;
        let existing = {
            let mut state = lock_unpoisoned(&self.state);
            if let Some(existing) = state.routes.get(key) {
                (
                    self.route_matches(
                        existing,
                        &route.request,
                        route.package_generation,
                        &route.spec,
                    ),
                    existing.spec.connection_generation,
                    Some(ExistingRoute {
                        runtime: existing.runtime.clone(),
                        spec: existing.spec.clone(),
                    }),
                )
            } else {
                let result = ExistingRoute {
                    runtime: route.runtime.clone(),
                    spec: route.spec.clone(),
                };
                state.routes.insert(key.clone(), route);
                (true, 0, Some(result))
            }
        };
        if existing.0 {
            return Ok(existing
                .2
                .expect("BackupAgent route insertion/reuse must retain a route"));
        }
        if existing.1 == request_generation {
            self.retire_route_and_destroy_on_main(key, existing.1);
        }
        Err("BackupAgent create raced with a different generation-bound entry".to_owned())
    }

    fn route_matches(
        &self,
        route: &AgentRoute,
        request: &NativeBackupAgentScheduleRequest,
        package_generation: u64,
        spec: &AgentBindSpec,
    ) -> bool {
        route.start_seq == self.start_seq
            && route.package_generation != 0
            && route.package_generation == package_generation
            && route.active.load(Ordering::Acquire)
            && route.request.eq(request)
            && route.spec.eq(spec)
    }

    /// Retires only the exact route that failed same-generation revalidation.  The active bit is
    /// cleared while holding the map lock, so an already-issued agent Binder fails before its
    /// app-host entry is removed.  The app callback itself runs only after the lock is released.
    fn retire_route_and_destroy_on_main(&self, key: &AgentKey, connection_generation: u64) {
        let route = {
            let mut state = lock_unpoisoned(&self.state);
            let matches = matches!(
                state.routes.get(key),
                Some(route)
                    if route.start_seq == self.start_seq
                        && route.spec.connection_generation == connection_generation
            );
            if !matches {
                None
            } else {
                state
                    .routes
                    .get(key)
                    .expect("checked BackupAgent route")
                    .active
                    .store(false, Ordering::Release);
                state.routes.remove(key)
            }
        };
        if let Some(route) = route {
            if let Err(error) = route.runtime.schedule_destroy(
                key.target_user_id,
                key.package_name.clone(),
                connection_generation,
            ) {
                // The outer endpoint stays terminal even if its already-valid app-host teardown
                // unexpectedly rejects.  Do not restore a stale route or report readiness.
                log::error!("retiring stale BackupAgent app-host entry failed: {error}");
            }
        }
    }

    fn send_create_failed(
        &self,
        request: &NativeBackupAgentScheduleRequest,
        callback: &Strong<dyn INativeBackupAgentConnectionCallback>,
        detail: &str,
    ) {
        let generation = match wire_long(request.connection_generation) {
            Ok(generation) => generation,
            Err(error) => {
                log::error!("cannot report BackupAgent creation failure: {error}");
                return;
            }
        };
        let _ = callback.r#agentCreateFailed(
            generation,
            request.target_user_id,
            &request.package_name,
            detail,
        );
    }

    fn remove_route_if_exact(&self, key: &AgentKey, connection_generation: u64) {
        let mut state = lock_unpoisoned(&self.state);
        let retire = match state.routes.get(key) {
            Some(route)
                if route.start_seq == self.start_seq
                    && route.spec.connection_generation == connection_generation =>
            {
                route.active.store(false, Ordering::Release);
                true
            }
            _ => false,
        };
        if retire {
            let _ = state.routes.remove(key);
        }
    }

    fn agent_created(
        &self,
        key: &AgentKey,
        connection_generation: u64,
        callback: &Strong<dyn INativeBackupAgentConnectionCallback>,
        endpoint: Arc<dyn NativeBackupAgentEndpoint>,
    ) -> Result<(), String> {
        let binder = {
            let mut state = lock_unpoisoned(&self.state);
            let route = state.routes.get_mut(key).ok_or_else(|| {
                "BackupAgent creation callback arrived after its route was retired".to_owned()
            })?;
            if route.start_seq != self.start_seq
                || route.spec.connection_generation != connection_generation
                || !route.active.load(Ordering::Acquire)
            {
                return Err(
                    "BackupAgent creation callback does not match the current entry".to_owned(),
                );
            }
            if let (Some(existing_endpoint), Some(existing_binder)) =
                (route.endpoint.as_ref(), route.binder.as_ref())
            {
                if !arc_data_ptr_eq(existing_endpoint, &endpoint) {
                    return Err(
                        "BackupAgent runtime replaced an existing endpoint for one generation"
                            .to_owned(),
                    );
                }
                existing_binder.clone()
            } else if route.endpoint.is_none() && route.binder.is_none() {
                let binder = BnNativeBackupAgent::new_binder(
                    NativeBackupAgentBinder {
                        endpoint: endpoint.clone(),
                        active: route.active.clone(),
                        connection_generation,
                        target_user_id: key.target_user_id,
                    },
                    BinderFeatures::default(),
                );
                route.endpoint = Some(endpoint);
                route.binder = Some(binder.clone());
                binder
            } else {
                return Err("BackupAgent route retained only half of its Binder state".to_owned());
            }
        };
        let generation = wire_long(connection_generation)?;
        match callback.r#agentCreated(generation, key.target_user_id, &key.package_name, &binder) {
            Ok(()) => Ok(()),
            Err(status) => {
                self.remove_route_if_exact(key, connection_generation);
                Err(format!(
                    "AMS rejected BackupAgent creation callback: {status:?}"
                ))
            }
        }
    }

    fn agent_create_failed(
        &self,
        key: &AgentKey,
        connection_generation: u64,
        callback: &Strong<dyn INativeBackupAgentConnectionCallback>,
        detail: &str,
    ) -> Result<(), String> {
        self.remove_route_if_exact(key, connection_generation);
        callback
            .r#agentCreateFailed(
                wire_long(connection_generation)?,
                key.target_user_id,
                &key.package_name,
                detail,
            )
            .map_err(|status| format!("AMS rejected BackupAgent failure callback: {status:?}"))
    }

    pub(crate) fn destroy_on_main(
        self: &Arc<Self>,
        target_user_id: i32,
        package_name: String,
        connection_generation: u64,
    ) -> Result<(), String> {
        self.scheduler
            .require_current("scheduleDestroyBackupAgent")?;
        let key = AgentKey {
            target_user_id,
            package_name,
        };
        let route = {
            let mut state = lock_unpoisoned(&self.state);
            match state.routes.get(&key) {
                Some(route)
                    if route.start_seq == self.start_seq
                        && route.spec.connection_generation == connection_generation =>
                {
                    // Retire the external Binder capability before removing this route or calling
                    // application code. A late Binder-pool operation then fails immediately.
                    route.active.store(false, Ordering::Release);
                    state.routes.remove(&key)
                }
                // Destroy is oneway.  A stale, unknown, or already-terminal generation must not
                // allocate replacement state or affect a newer agent.
                _ => None,
            }
        };
        if let Some(route) = route {
            // The app-host runtime now performs its own exact entry retirement/onDestroy inline
            // on this same Handler.
            route.runtime.schedule_destroy(
                target_user_id,
                key.package_name,
                connection_generation,
            )?;
        }
        Ok(())
    }
}

struct ExistingRoute {
    runtime: Arc<ActivityThreadBackupAgentRuntime>,
    spec: AgentBindSpec,
}

struct WireConnectionCallback {
    controller: Weak<ActivityThreadBackupAgentController>,
    key: AgentKey,
    connection_generation: u64,
    callback: Strong<dyn INativeBackupAgentConnectionCallback>,
}

impl BackupAgentConnectionCallback for WireConnectionCallback {
    fn agent_created(
        &self,
        connection_generation: u64,
        target_user_id: i32,
        package_name: &str,
        endpoint: Arc<dyn NativeBackupAgentEndpoint>,
    ) -> Result<(), String> {
        if connection_generation != self.connection_generation
            || target_user_id != self.key.target_user_id
            || package_name != self.key.package_name
        {
            return Err("BackupAgent runtime created a mismatched endpoint".to_owned());
        }
        self.controller
            .upgrade()
            .ok_or_else(|| "ActivityThread BackupAgent controller was released".to_owned())?
            .agent_created(&self.key, connection_generation, &self.callback, endpoint)
    }

    fn agent_create_failed(
        &self,
        connection_generation: u64,
        target_user_id: i32,
        package_name: &str,
        detail: &str,
    ) -> Result<(), String> {
        if connection_generation != self.connection_generation
            || target_user_id != self.key.target_user_id
            || package_name != self.key.package_name
        {
            return Err("BackupAgent runtime failed a mismatched endpoint".to_owned());
        }
        self.controller
            .upgrade()
            .ok_or_else(|| "ActivityThread BackupAgent controller was released".to_owned())?
            .agent_create_failed(&self.key, connection_generation, &self.callback, detail)
    }
}

#[derive(Clone)]
struct WireOperationCallback {
    callback: Strong<dyn INativeBackupAgentOperationCallback>,
    target_user_id: i32,
}

impl BackupAgentOperationCallback for WireOperationCallback {
    fn operation_complete(
        &self,
        target_user_id: i32,
        wire_token: i32,
        operation_generation: u64,
        result: i64,
    ) -> Result<(), String> {
        if target_user_id != self.target_user_id || wire_token <= 0 {
            return Err("BackupAgent operation callback target/token mismatched".to_owned());
        }
        self.callback
            .r#operationComplete(
                target_user_id,
                wire_token,
                wire_long(operation_generation)?,
                result,
            )
            .map_err(|status| format!("Backup operation callback Binder failed: {status:?}"))
    }
}

/// Per-agent Binder facade.  This is the independent API-34 `IBackupAgent` endpoint, not another
/// ApplicationThread Binder.  Its seven synchronous data calls execute on Binder pool threads;
/// only create/destroy crosses the ActivityThread main Handler.
struct NativeBackupAgentBinder {
    endpoint: Arc<dyn NativeBackupAgentEndpoint>,
    active: Arc<AtomicBool>,
    connection_generation: u64,
    target_user_id: i32,
}

impl NativeBackupAgentBinder {
    fn validate_operation(
        &self,
        connection_generation: i64,
        operation_generation: i64,
        target_user_id: i32,
        token: i32,
        operation: &str,
    ) -> Result<(u64, u64), String> {
        if !self.active.load(Ordering::Acquire) {
            return Err(format!("{operation} reached a destroyed BackupAgent"));
        }
        let connection_generation =
            positive_wire_long(connection_generation, "Backup agent connection generation")?;
        let operation_generation =
            positive_wire_long(operation_generation, "Backup operation generation")?;
        if connection_generation != self.connection_generation
            || target_user_id != self.target_user_id
            || token <= 0
        {
            return Err(format!(
                "{operation} does not match this BackupAgent generation"
            ));
        }
        Ok((connection_generation, operation_generation))
    }

    fn operation_callback(
        &self,
        callback: &Strong<dyn INativeBackupAgentOperationCallback>,
    ) -> Arc<dyn BackupAgentOperationCallback> {
        Arc::new(WireOperationCallback {
            callback: callback.clone(),
            target_user_id: self.target_user_id,
        })
    }

    fn required_descriptor(
        descriptor: &Option<ParcelFileDescriptor>,
        name: &str,
    ) -> Result<ParcelFileDescriptor, String> {
        let descriptor = descriptor
            .as_ref()
            .ok_or_else(|| format!("BackupAgent {name} descriptor is absent"))?;
        // Always dup, including a local Binder optimization, before this facade transfers ownership
        // into app-host execution.
        duplicate_backup_agent_descriptor(descriptor)
    }
}

impl Interface for NativeBackupAgentBinder {}

impl INativeBackupAgent for NativeBackupAgentBinder {
    fn r#doBackup(
        &self,
        request: &WireKeyValueBackupRequest,
        callback: &Strong<dyn INativeBackupAgentOperationCallback>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let (connection_generation, operation_generation) = self
            .validate_operation(
                request.r#connectionGeneration,
                request.r#operationGeneration,
                request.r#targetUserId,
                request.r#token,
                "doBackup",
            )
            .map_err(illegal_state)?;
        self.endpoint
            .do_backup(AgentKeyValueBackupCall {
                connection_generation,
                operation_generation,
                target_user_id: self.target_user_id,
                wire_token: request.r#token,
                old_state: Self::required_descriptor(&request.r#oldState, "old-state")
                    .map_err(illegal_state)?,
                data: Self::required_descriptor(&request.r#data, "data").map_err(illegal_state)?,
                new_state: Self::required_descriptor(&request.r#newState, "new-state")
                    .map_err(illegal_state)?,
                quota_bytes: request.r#quotaBytes,
                transport_flags: request.r#transportFlags,
                callback: self.operation_callback(callback),
            })
            .map_err(illegal_state)
    }

    fn r#doFullBackup(
        &self,
        request: &WireFullBackupRequest,
        callback: &Strong<dyn INativeBackupAgentOperationCallback>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let (connection_generation, operation_generation) = self
            .validate_operation(
                request.r#connectionGeneration,
                request.r#operationGeneration,
                request.r#targetUserId,
                request.r#token,
                "doFullBackup",
            )
            .map_err(illegal_state)?;
        self.endpoint
            .do_full_backup(AgentFullBackupCall {
                connection_generation,
                operation_generation,
                target_user_id: self.target_user_id,
                wire_token: request.r#token,
                data: Self::required_descriptor(&request.r#data, "data").map_err(illegal_state)?,
                quota_bytes: request.r#quotaBytes,
                transport_flags: request.r#transportFlags,
                callback: self.operation_callback(callback),
            })
            .map_err(illegal_state)
    }

    fn r#doMeasureFullBackup(
        &self,
        request: &WireMeasureFullBackupRequest,
        callback: &Strong<dyn INativeBackupAgentOperationCallback>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let (connection_generation, operation_generation) = self
            .validate_operation(
                request.r#connectionGeneration,
                request.r#operationGeneration,
                request.r#targetUserId,
                request.r#token,
                "doMeasureFullBackup",
            )
            .map_err(illegal_state)?;
        self.endpoint
            .do_measure_full_backup(AgentMeasureFullBackupCall {
                connection_generation,
                operation_generation,
                target_user_id: self.target_user_id,
                wire_token: request.r#token,
                quota_bytes: request.r#quotaBytes,
                transport_flags: request.r#transportFlags,
                callback: self.operation_callback(callback),
            })
            .map_err(illegal_state)
    }

    fn r#doQuotaExceeded(
        &self,
        request: &WireQuotaExceededRequest,
        callback: &Strong<dyn INativeBackupAgentOperationCallback>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let (connection_generation, operation_generation) = self
            .validate_operation(
                request.r#connectionGeneration,
                request.r#operationGeneration,
                request.r#targetUserId,
                request.r#token,
                "doQuotaExceeded",
            )
            .map_err(illegal_state)?;
        self.endpoint
            .do_quota_exceeded(AgentQuotaExceededCall {
                connection_generation,
                operation_generation,
                target_user_id: self.target_user_id,
                wire_token: request.r#token,
                backup_data_bytes: request.r#backupDataBytes,
                quota_bytes: request.r#quotaBytes,
                callback: self.operation_callback(callback),
            })
            .map_err(illegal_state)
    }

    fn r#doRestore(
        &self,
        request: &WireRestoreRequest,
        callback: &Strong<dyn INativeBackupAgentOperationCallback>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let (connection_generation, operation_generation) = self
            .validate_operation(
                request.r#connectionGeneration,
                request.r#operationGeneration,
                request.r#targetUserId,
                request.r#token,
                "doRestore",
            )
            .map_err(illegal_state)?;
        let source_version_code = u64::try_from(request.r#sourceVersionCode)
            .map_err(|_| illegal_state("Backup restore source version code is negative"))?;
        self.endpoint
            .do_restore(AgentKeyValueRestoreCall {
                connection_generation,
                operation_generation,
                wire_token: request.r#token,
                source_version_code,
                data: Self::required_descriptor(&request.r#data, "data").map_err(illegal_state)?,
                new_state: Self::required_descriptor(&request.r#newState, "new-state")
                    .map_err(illegal_state)?,
                excluded_keys: request.r#excludedKeys.clone(),
                callback: self.operation_callback(callback),
            })
            .map_err(illegal_state)
    }

    fn r#doRestoreFile(
        &self,
        request: &WireRestoreFileRequest,
        callback: &Strong<dyn INativeBackupAgentOperationCallback>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let (connection_generation, operation_generation) = self
            .validate_operation(
                request.r#connectionGeneration,
                request.r#operationGeneration,
                request.r#targetUserId,
                request.r#token,
                "doRestoreFile",
            )
            .map_err(illegal_state)?;
        let size = u64::try_from(request.r#size)
            .map_err(|_| illegal_state("Backup restore-file size is negative"))?;
        let mode = u64::try_from(request.r#mode)
            .map_err(|_| illegal_state("Backup restore-file mode is negative"))?;
        let modified_time_seconds = u64::try_from(request.r#modifiedTimeSeconds)
            .map_err(|_| illegal_state("Backup restore-file modified time is negative"))?;
        self.endpoint
            .do_restore_file(AgentRestoreFileCall {
                connection_generation,
                operation_generation,
                wire_token: request.r#token,
                data: Self::required_descriptor(&request.r#data, "data").map_err(illegal_state)?,
                size,
                file_type: request.r#type,
                domain: request.r#domain.clone(),
                path: request.r#path.clone(),
                mode,
                modified_time_seconds,
                callback: self.operation_callback(callback),
            })
            .map_err(illegal_state)
    }

    fn r#doRestoreFinished(
        &self,
        request: &WireRestoreFinishedRequest,
        callback: &Strong<dyn INativeBackupAgentOperationCallback>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let (connection_generation, operation_generation) = self
            .validate_operation(
                request.r#connectionGeneration,
                request.r#operationGeneration,
                request.r#targetUserId,
                request.r#token,
                "doRestoreFinished",
            )
            .map_err(illegal_state)?;
        self.endpoint
            .do_restore_finished(AgentRestoreFinishedCall {
                connection_generation,
                operation_generation,
                wire_token: request.r#token,
                callback: self.operation_callback(callback),
            })
            .map_err(illegal_state)
    }
}

pub(crate) fn destroy_request_from_wire(
    target_user_id: i32,
    package_name: &str,
    connection_generation: i64,
) -> Result<(i32, String, u64), String> {
    if target_user_id < 0 || package_name.is_empty() {
        return Err("Backup agent destroy target is invalid".to_owned());
    }
    Ok((
        target_user_id,
        package_name.to_owned(),
        positive_wire_long(connection_generation, "Backup agent connection generation")?,
    ))
}

fn positive_wire_long(value: i64, label: &str) -> Result<u64, String> {
    u64::try_from(value)
        .ok()
        .filter(|value| *value != 0)
        .ok_or_else(|| format!("{label} must be a positive signed long"))
}

fn wire_long(value: u64) -> Result<i64, String> {
    i64::try_from(value).map_err(|_| "Backup generation exceeds signed AIDL long".to_owned())
}
