// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Backup-side explicit service connection for the SharedStorageBackup OBB authority.
//!
//! This adapter implements Backup's required `BackupFullRestoreObbEffects` contract without
//! copying tar parsing, timeout ownership, or restore policy out of Backup.

use crate::{
    NativeObbAuthority, ObbBackupRequest, ObbFileType, ObbRestoreRequest, ObbTerminalStatus,
};
use binder::{
    BinderFeatures, DeathRecipient, IBinder, Interface, ParcelFileDescriptor, SpIBinder, Strong,
    ThreadState,
};
use native_backup::{
    BackupAgentRestoreRequest, BackupFullRestoreObbEffects, FullRestoreFileCallback,
    FullRestoreFileMetadata, FullRestoreFileTerminal, FullRestoreFileType,
};
use native_shared_storage_backup_aidl::aidl::com::android::sharedstoragebackup::nativeobb::INativeObbBackupService::INativeObbBackupService;
use native_shared_storage_backup_aidl::aidl::com::android::sharedstoragebackup::nativeobb::INativeObbOperationCallback::{
    BnNativeObbOperationCallback, INativeObbOperationCallback,
};
use native_shared_storage_backup_aidl::aidl::com::android::sharedstoragebackup::nativeobb::NativeObbBackupRequest::NativeObbBackupRequest;
use native_shared_storage_backup_aidl::aidl::com::android::sharedstoragebackup::nativeobb::NativeObbRestoreRequest::NativeObbRestoreRequest;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// Exact API-34 package containing the privileged SharedStorageBackup OBB service.
pub const OBB_SERVICE_PACKAGE: &str = "com.android.sharedstoragebackup";
/// Exact explicit service class selected by Backup's D03 binding owner.
pub const OBB_SERVICE_CLASS: &str = "com.android.sharedstoragebackup.ObbBackupService";
/// Signature permission required on the exported service and checked for the Backup caller.
pub const OBB_SERVICE_PERMISSION: &str = "android.permission.CONFIRM_FULL_BACKUP";
/// User in which Backup explicitly binds the single privileged OBB service.
pub const SYSTEM_USER_ID: i32 = 0;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Live Package facts for the exact explicit service component.  The adapter does not resolve an
/// action, implicit intent, alternate user, or replacement package.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObbServiceFacts {
    /// User in which Package resolved the service; this must be the system user.
    pub user_id: i32,
    /// Current service UID used to authenticate generated operation callbacks.
    pub uid: u32,
    /// Resolved package name, required to equal [`OBB_SERVICE_PACKAGE`].
    pub package_name: String,
    /// Resolved class name, required to equal [`OBB_SERVICE_CLASS`].
    pub class_name: String,
    /// Whether Package currently reports the component enabled.
    pub enabled: bool,
    /// Whether Package reports the component exported for Backup's cross-process bind.
    pub exported: bool,
    /// Whether the package is signed by the platform signing authority.
    pub platform_signed: bool,
    /// Whether the package is installed as a privileged system application.
    pub privileged: bool,
    /// Permission declared by the service, required to equal [`OBB_SERVICE_PERMISSION`].
    pub required_permission: Option<String>,
}

/// Live Package-authority lookup for the exact explicit system-user OBB service component.
pub trait ObbServiceFactsSource: Send + Sync + 'static {
    /// Returns current component, signature, privilege, permission, and UID facts without fallback.
    fn resolve_explicit_system_obb_service(&self) -> Result<Option<ObbServiceFacts>, String>;
}

/// Typed Native AIDL projection of one validated Backup full-restore OBB entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObbRestoreWireRequest {
    /// Nonzero Backup operation token, scoped with [`Self::user_id`].
    pub operation_id: u64,
    /// Android user whose package OBB root receives the entry.
    pub user_id: i32,
    /// Installed package that owns the target OBB root.
    pub package_name: String,
    /// Exact unpadded payload byte count from Backup's tar header.
    pub file_size: u64,
    /// Regular-file or zero-length directory entry type.
    pub file_type: ObbFileType,
    /// Canonical path relative to `Android/obb/<package>`.
    pub relative_path: String,
    /// Archived mode retained for the contract but not applied to API-34 shared storage.
    pub mode: u64,
    /// Archived Unix mtime retained alongside the suppressed shared-storage mode.
    pub modified_time_seconds: u64,
}

/// Exactly-once terminal callback for one accepted Native AIDL backup or restore token.
pub type ObbWireTerminal = Arc<dyn Fn(ObbTerminalStatus) + Send + Sync + 'static>;
/// Notification that all operations attached to one service connection generation lost Binder.
pub type ObbConnectionDeath = Arc<dyn Fn(u64) + Send + Sync + 'static>;

/// D03/generated-AIDL seam for one explicit system-user service binding.
///
/// `start_*` returns `Err` only before generated Binder parceling transfers the PFD.  Accepted
/// calls deliver exactly one callback unless the connection generation dies, in which case the
/// registered death listener owns all local terminals.  `stop_user` is synchronous and returns
/// only after the remote authority has drained that user's blocking oneway workers.
pub trait NativeObbServiceConnection: Send + Sync + 'static {
    /// Installs the single listener that closes local terminals when an endpoint generation dies.
    fn set_death_listener(&self, listener: ObbConnectionDeath) -> Result<(), String>;
    /// Confirms that the connected endpoint still matches all current Package facts.
    fn is_connected_to(&self, facts: &ObbServiceFacts) -> Result<bool, String>;
    /// Returns the current nonzero monotonically increasing connection generation.
    fn generation(&self) -> Result<u64, String>;
    /// Queries remote Storage/user readiness through the authenticated service endpoint.
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String>;
    /// Transfers the restore input PFD only if the endpoint still has `connection_generation`.
    ///
    /// `Ok` guarantees one terminal or generation-death notification; `Err` precedes remote PFD
    /// transfer so Backup can fail the file without waiting for a callback.
    fn start_restore(
        &self,
        connection_generation: u64,
        request: ObbRestoreWireRequest,
        input: ParcelFileDescriptor,
        terminal: ObbWireTerminal,
    ) -> Result<(), String>;
    /// Transfers the full-backup output PFD only for the expected endpoint generation.
    ///
    /// Accepted requests preserve Android chunked tar/EOD framing and exactly-once terminal order.
    fn start_backup(
        &self,
        connection_generation: u64,
        request: ObbBackupRequest,
        output: ParcelFileDescriptor,
        terminal: ObbWireTerminal,
    ) -> Result<(), String>;
    /// Cancels only the matching user/token with the supplied timeout, death, stop, or cancel cause.
    fn cancel_operation(
        &self,
        user_id: i32,
        operation_id: u64,
        reason: ObbTerminalStatus,
    ) -> Result<(), String>;
    /// Synchronously asks the remote authority to cancel and drain every operation for `user_id`.
    fn stop_user(&self, user_id: i32) -> Result<(), String>;
}

struct ActiveRestore {
    connection_generation: u64,
    terminal: Option<FullRestoreFileCallback>,
}

struct ActiveBackup {
    connection_generation: u64,
    terminal: Option<ObbWireTerminal>,
}

#[derive(Default)]
struct AdapterState {
    restores: BTreeMap<(i32, u64), ActiveRestore>,
    backups: BTreeMap<(i32, u64), ActiveBackup>,
}

/// Owner-local implementation injected into Backup's `NativeFullStreamRestoreRuntime` and real
/// adb/full-backup OBB consumer path.
///
/// Backup retains tar parsing, operation deadlines, cancellation policy, and restore state; this
/// adapter owns only explicit system-user binding validation, PFD transfer, generation/death
/// correlation, and exactly-once local terminals.
pub struct NativeBackupObbAdapter {
    facts: Arc<dyn ObbServiceFactsSource>,
    connection: Arc<dyn NativeObbServiceConnection>,
    state: Mutex<AdapterState>,
    self_weak: Mutex<Weak<NativeBackupObbAdapter>>,
}

impl NativeBackupObbAdapter {
    /// Constructs the Backup effect adapter and registers its sole connection-death listener.
    ///
    /// Construction fails closed when the connection cannot provide death notification; no local
    /// success fallback or alternate component is installed.
    pub fn new(
        facts: Arc<dyn ObbServiceFactsSource>,
        connection: Arc<dyn NativeObbServiceConnection>,
    ) -> Result<Arc<Self>, String> {
        let adapter = Arc::new(Self {
            facts,
            connection,
            state: Mutex::new(AdapterState::default()),
            self_weak: Mutex::new(Weak::new()),
        });
        *lock_unpoisoned(&adapter.self_weak) = Arc::downgrade(&adapter);
        let weak: Weak<Self> = Arc::downgrade(&adapter);
        adapter
            .connection
            .set_death_listener(Arc::new(move |generation| {
                if let Some(adapter) = weak.upgrade() {
                    adapter.connection_died(generation);
                }
            }))?;
        Ok(adapter)
    }

    fn validated_service_facts(&self) -> Result<ObbServiceFacts, String> {
        let facts = self
            .facts
            .resolve_explicit_system_obb_service()?
            .ok_or_else(|| "SharedStorageBackup OBB service did not resolve".to_owned())?;
        if facts.user_id != SYSTEM_USER_ID
            || facts.package_name != OBB_SERVICE_PACKAGE
            || facts.class_name != OBB_SERVICE_CLASS
            || !facts.enabled
            || !facts.exported
            || !facts.platform_signed
            || !facts.privileged
            || facts.uid / 100_000 != SYSTEM_USER_ID as u32
            || facts.required_permission.as_deref() != Some(OBB_SERVICE_PERMISSION)
        {
            return Err(
                "SharedStorageBackup explicit component is not the privileged API-34 service"
                    .to_owned(),
            );
        }
        Ok(facts)
    }

    fn connection_died(&self, generation: u64) {
        let (restore_terminals, backup_terminals) = {
            let mut state = lock_unpoisoned(&self.state);
            let restore_keys = state
                .restores
                .iter()
                .filter(|(_, operation)| operation.connection_generation == generation)
                .map(|(key, _)| *key)
                .collect::<Vec<_>>();
            let restore_terminals = restore_keys
                .into_iter()
                .filter_map(|key| {
                    state
                        .restores
                        .remove(&key)
                        .and_then(|mut operation| operation.terminal.take())
                })
                .collect::<Vec<_>>();
            let backup_keys = state
                .backups
                .iter()
                .filter(|(_, operation)| operation.connection_generation == generation)
                .map(|(key, _)| *key)
                .collect::<Vec<_>>();
            let backup_terminals = backup_keys
                .into_iter()
                .filter_map(|key| {
                    state
                        .backups
                        .remove(&key)
                        .and_then(|mut operation| operation.terminal.take())
                })
                .collect::<Vec<_>>();
            (restore_terminals, backup_terminals)
        };
        for terminal in restore_terminals {
            terminal(FullRestoreFileTerminal {
                success: false,
                timed_out: false,
            });
        }
        for terminal in backup_terminals {
            terminal(ObbTerminalStatus::BinderDied);
        }
    }

    fn complete_restore(&self, user_id: i32, operation_id: u64, status: ObbTerminalStatus) {
        let terminal = lock_unpoisoned(&self.state)
            .restores
            .remove(&(user_id, operation_id))
            .and_then(|mut operation| operation.terminal.take());
        if let Some(terminal) = terminal {
            terminal(FullRestoreFileTerminal {
                success: status.is_success(),
                timed_out: status.timed_out(),
            });
        }
    }

    fn remove_restore(&self, user_id: i32, operation_id: u64) -> bool {
        lock_unpoisoned(&self.state)
            .restores
            .remove(&(user_id, operation_id))
            .is_some()
    }

    fn complete_backup(&self, user_id: i32, operation_id: u64, status: ObbTerminalStatus) {
        let terminal = lock_unpoisoned(&self.state)
            .backups
            .remove(&(user_id, operation_id))
            .and_then(|mut operation| operation.terminal.take());
        if let Some(terminal) = terminal {
            terminal(status);
        }
    }

    fn remove_backup(&self, user_id: i32, operation_id: u64) -> bool {
        lock_unpoisoned(&self.state)
            .backups
            .remove(&(user_id, operation_id))
            .is_some()
    }

    /// Entry used by Backup's existing operation-timeout owner; the adapter does not create a
    /// timer or substitute a local deadline.
    ///
    /// Cancellation is scoped by Android user and Backup operation token.
    pub fn timeout_operation(&self, user_id: i32, operation_id: u64) -> Result<(), String> {
        self.connection
            .cancel_operation(user_id, operation_id, ObbTerminalStatus::TimedOut)
    }
}

impl BackupFullRestoreObbEffects for NativeBackupObbAdapter {
    fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
        let facts = self.validated_service_facts()?;
        Ok(self.connection.is_connected_to(&facts)? && self.connection.is_user_ready(user_id)?)
    }

    fn start_restore_obb(
        &self,
        request: &BackupAgentRestoreRequest,
        metadata: FullRestoreFileMetadata,
        input: ParcelFileDescriptor,
        terminal: FullRestoreFileCallback,
    ) -> Result<(), String> {
        if metadata.package_name != request.package.package_name
            || metadata.domain != "obb"
            || request.package.user_id != request.user_id
        {
            return Err("Backup supplied mismatched OBB restore facts".to_owned());
        }
        let file_type = match metadata.file_type {
            FullRestoreFileType::File => ObbFileType::File,
            FullRestoreFileType::Directory => ObbFileType::Directory,
        };
        let owner_request = ObbRestoreRequest {
            operation_id: request.operation_id,
            user_id: request.user_id,
            package_name: metadata.package_name.clone(),
            path: metadata.path.clone(),
            size: metadata.size,
            file_type,
            mode: metadata.mode,
            modified_time_seconds: metadata.modified_time_seconds,
        };
        NativeObbAuthority::validate_restore_request(&owner_request)
            .map_err(|error| error.to_string())?;
        if !self.is_user_ready(request.user_id)? {
            return Err(format!(
                "SharedStorageBackup OBB service is unavailable for user {}",
                request.user_id
            ));
        }
        let generation = self.connection.generation()?;
        if generation == 0 {
            return Err("SharedStorageBackup OBB connection has zero generation".to_owned());
        }
        {
            let mut state = lock_unpoisoned(&self.state);
            let key = (request.user_id, request.operation_id);
            if state.restores.contains_key(&key) || state.backups.contains_key(&key) {
                return Err(format!(
                    "OBB operation {} started twice",
                    request.operation_id
                ));
            }
            state.restores.insert(
                key,
                ActiveRestore {
                    connection_generation: generation,
                    terminal: Some(terminal),
                },
            );
        }
        let weak = lock_unpoisoned(&self.self_weak).clone();
        let user_id = request.user_id;
        let operation_id = request.operation_id;
        let completion: ObbWireTerminal = Arc::new(move |status| {
            if let Some(adapter) = weak.upgrade() {
                adapter.complete_restore(user_id, operation_id, status);
            }
        });
        let wire = ObbRestoreWireRequest {
            operation_id: request.operation_id,
            user_id: request.user_id,
            package_name: metadata.package_name,
            file_size: metadata.size,
            file_type,
            relative_path: metadata.path,
            mode: metadata.mode,
            modified_time_seconds: metadata.modified_time_seconds,
        };
        if let Err(error) = self
            .connection
            .start_restore(generation, wire, input, completion)
        {
            if self.remove_restore(request.user_id, request.operation_id) {
                return Err(error);
            }
            // Connection death won the submit race and already delivered the sole local terminal.
            return Ok(());
        }
        Ok(())
    }

    fn cancel_operation(&self, user_id: i32, operation_id: u64) -> Result<(), String> {
        self.connection
            .cancel_operation(user_id, operation_id, ObbTerminalStatus::Cancelled)
    }

    fn stop_user(&self, user_id: i32) -> Result<(), String> {
        let remote_stop = self.connection.stop_user(user_id);
        let (restore_terminals, backup_terminals) = {
            let mut state = lock_unpoisoned(&self.state);
            let restore_keys = state
                .restores
                .keys()
                .filter(|(owner_user, _)| *owner_user == user_id)
                .copied()
                .collect::<Vec<_>>();
            let restore_terminals = restore_keys
                .into_iter()
                .filter_map(|key| {
                    state
                        .restores
                        .remove(&key)
                        .and_then(|mut operation| operation.terminal.take())
                })
                .collect::<Vec<_>>();
            let backup_keys = state
                .backups
                .keys()
                .filter(|(owner_user, _)| *owner_user == user_id)
                .copied()
                .collect::<Vec<_>>();
            let backup_terminals = backup_keys
                .into_iter()
                .filter_map(|key| {
                    state
                        .backups
                        .remove(&key)
                        .and_then(|mut operation| operation.terminal.take())
                })
                .collect::<Vec<_>>();
            (restore_terminals, backup_terminals)
        };
        for terminal in restore_terminals {
            terminal(FullRestoreFileTerminal {
                success: false,
                timed_out: false,
            });
        }
        for terminal in backup_terminals {
            terminal(ObbTerminalStatus::UserStopped);
        }
        remote_stop
    }
}

/// Real OBB full-backup path consumed by adb/full-backup orchestration.
pub trait BackupObbFullBackupEffects: Send + Sync + 'static {
    /// Starts the real adb/full-backup OBB consumer path and transfers `output` on acceptance.
    ///
    /// The selected system-user service must match live signature, privilege, component, and
    /// permission facts; `Ok` guarantees one terminal for the exact user/token and PFD.
    fn start_backup_obbs(
        &self,
        request: ObbBackupRequest,
        output: ParcelFileDescriptor,
        terminal: ObbWireTerminal,
    ) -> Result<(), String>;
}

impl BackupObbFullBackupEffects for NativeBackupObbAdapter {
    fn start_backup_obbs(
        &self,
        request: ObbBackupRequest,
        output: ParcelFileDescriptor,
        terminal: ObbWireTerminal,
    ) -> Result<(), String> {
        NativeObbAuthority::validate_backup_request(&request).map_err(|error| error.to_string())?;
        if !self.is_user_ready(request.user_id)? {
            return Err(format!(
                "SharedStorageBackup OBB service is unavailable for user {}",
                request.user_id
            ));
        }
        let generation = self.connection.generation()?;
        if generation == 0 {
            return Err("SharedStorageBackup OBB connection has zero generation".to_owned());
        }
        let key = (request.user_id, request.operation_id);
        {
            let mut state = lock_unpoisoned(&self.state);
            if state.backups.contains_key(&key) || state.restores.contains_key(&key) {
                return Err(format!(
                    "OBB operation {} started twice",
                    request.operation_id
                ));
            }
            state.backups.insert(
                key,
                ActiveBackup {
                    connection_generation: generation,
                    terminal: Some(terminal),
                },
            );
        }
        let weak = lock_unpoisoned(&self.self_weak).clone();
        let completion: ObbWireTerminal = Arc::new(move |status| {
            if let Some(adapter) = weak.upgrade() {
                adapter.complete_backup(key.0, key.1, status);
            }
        });
        if let Err(error) = self
            .connection
            .start_backup(generation, request, output, completion)
        {
            if self.remove_backup(key.0, key.1) {
                return Err(error);
            }
            // Connection death won the submit race and already delivered the sole local terminal.
            return Ok(());
        }
        Ok(())
    }
}

#[derive(Default)]
struct GeneratedConnectionState {
    generation: u64,
    facts: Option<ObbServiceFacts>,
    endpoint: Option<Strong<dyn INativeObbBackupService>>,
    endpoint_binder: Option<SpIBinder>,
    death: Option<DeathRecipient>,
}

/// Generated-AIDL half of the D03 service connection.  D03 remains the sole binding authority and
/// calls `publish_connected`/`publish_disconnected` for the exact explicit system-user component.
pub struct GeneratedNativeObbConnection {
    state: Mutex<GeneratedConnectionState>,
    death_listener: Mutex<Option<ObbConnectionDeath>>,
    self_weak: Mutex<Weak<GeneratedNativeObbConnection>>,
}

impl GeneratedNativeObbConnection {
    /// Creates an unbound connection at generation zero with no endpoint, facts, or death lease.
    pub fn new() -> Arc<Self> {
        let connection = Arc::new(Self {
            state: Mutex::new(GeneratedConnectionState::default()),
            death_listener: Mutex::new(None),
            self_weak: Mutex::new(Weak::new()),
        });
        *lock_unpoisoned(&connection.self_weak) = Arc::downgrade(&connection);
        connection
    }

    /// Publishes a freshly bound generated-AIDL endpoint for an exact D03 connection generation.
    ///
    /// The endpoint is accepted only for the system-user component with live platform signature,
    /// privileged status, required bind permission, and system-user UID. A remote endpoint is
    /// linked to death before publication, and an older or duplicate generation is rejected.
    pub fn publish_connected(
        &self,
        generation: u64,
        facts: ObbServiceFacts,
        endpoint_binder: &SpIBinder,
    ) -> Result<(), String> {
        if generation == 0
            || facts.user_id != SYSTEM_USER_ID
            || facts.package_name != OBB_SERVICE_PACKAGE
            || facts.class_name != OBB_SERVICE_CLASS
            || !facts.enabled
            || !facts.exported
            || !facts.platform_signed
            || !facts.privileged
            || facts.uid / 100_000 != SYSTEM_USER_ID as u32
            || facts.required_permission.as_deref() != Some(OBB_SERVICE_PERMISSION)
        {
            return Err("invalid explicit SharedStorageBackup connection facts".to_owned());
        }
        let endpoint = endpoint_binder
            .clone()
            .into_interface::<dyn INativeObbBackupService>()
            .map_err(|status| format!("invalid Native OBB service Binder: {status:?}"))?;
        let mut linked_binder = endpoint_binder.clone();
        let weak = lock_unpoisoned(&self.self_weak).clone();
        let mut death = Some(DeathRecipient::new(move || {
            if let Some(connection) = weak.upgrade() {
                connection.connection_lost(generation, false);
            }
        }));
        if linked_binder.is_remote() {
            let recipient = death
                .as_mut()
                .ok_or_else(|| "Native OBB death recipient is unavailable".to_owned())?;
            linked_binder
                .link_to_death(recipient)
                .map_err(|status| format!("link Native OBB service death: {status:?}"))?;
        }
        let accepted = {
            let mut state = lock_unpoisoned(&self.state);
            if state.endpoint.is_some() || generation <= state.generation {
                false
            } else {
                state.generation = generation;
                state.facts = Some(facts);
                state.endpoint = Some(endpoint);
                state.endpoint_binder = Some(linked_binder.clone());
                state.death = death.take();
                true
            }
        };
        if !accepted {
            if linked_binder.is_remote() {
                if let Some(mut rejected_death) = death.take() {
                    let _ = linked_binder.unlink_to_death(&mut rejected_death);
                }
            }
            return Err("Native OBB connection generation is not fresh".to_owned());
        }
        Ok(())
    }

    /// Removes the matching generation, unlinks its death recipient, and fails its active tokens.
    ///
    /// Stale disconnect notifications cannot tear down a newer bound endpoint.
    pub fn publish_disconnected(&self, generation: u64) {
        self.connection_lost(generation, true);
    }

    fn connection_lost(&self, generation: u64, unlink: bool) {
        let notify = {
            let mut state = lock_unpoisoned(&self.state);
            if state.generation != generation || state.endpoint.is_none() {
                false
            } else {
                let binder = state.endpoint_binder.take();
                let death = state.death.take();
                if unlink {
                    if let (Some(mut binder), Some(mut death)) = (binder, death) {
                        let _ = binder.unlink_to_death(&mut death);
                    }
                }
                state.endpoint = None;
                state.facts = None;
                true
            }
        };
        if notify {
            if let Some(listener) = lock_unpoisoned(&self.death_listener).clone() {
                listener(generation);
            }
        }
    }

    fn snapshot(&self) -> Result<(u64, u32, Strong<dyn INativeObbBackupService>), String> {
        let state = lock_unpoisoned(&self.state);
        Ok((
            state.generation,
            state
                .facts
                .as_ref()
                .ok_or_else(|| "Native OBB service is disconnected".to_owned())?
                .uid,
            state
                .endpoint
                .clone()
                .ok_or_else(|| "Native OBB service is disconnected".to_owned())?,
        ))
    }
}

struct GeneratedOperationCallback {
    expected_uid: u32,
    user_id: i32,
    operation_id: u64,
    terminal: ObbWireTerminal,
    completed: Mutex<bool>,
}

impl Interface for GeneratedOperationCallback {}

impl INativeObbOperationCallback for GeneratedOperationCallback {
    fn r#onTerminal(&self, user_id: i32, operation_id: i64, status: i32) -> binder::Result<()> {
        let valid = ThreadState::get_calling_uid() == self.expected_uid
            && user_id == self.user_id
            && u64::try_from(operation_id).ok() == Some(self.operation_id);
        let mut completed = lock_unpoisoned(&self.completed);
        if !*completed {
            *completed = true;
            let terminal = Arc::clone(&self.terminal);
            drop(completed);
            terminal(if valid {
                terminal_from_wire(status)
            } else {
                ObbTerminalStatus::BinderDied
            });
        }
        Ok(())
    }
}

impl NativeObbServiceConnection for GeneratedNativeObbConnection {
    fn set_death_listener(&self, listener: ObbConnectionDeath) -> Result<(), String> {
        let mut destination = lock_unpoisoned(&self.death_listener);
        if destination.is_some() {
            return Err("Native OBB death listener registered twice".to_owned());
        }
        *destination = Some(listener);
        Ok(())
    }

    fn is_connected_to(&self, facts: &ObbServiceFacts) -> Result<bool, String> {
        let state = lock_unpoisoned(&self.state);
        Ok(state.endpoint.is_some() && state.facts.as_ref() == Some(facts))
    }

    fn generation(&self) -> Result<u64, String> {
        let state = lock_unpoisoned(&self.state);
        if state.endpoint.is_none() {
            return Err("Native OBB service is disconnected".to_owned());
        }
        Ok(state.generation)
    }

    fn is_user_ready(&self, user_id: i32) -> Result<bool, String> {
        let (_, _, endpoint) = self.snapshot()?;
        endpoint
            .r#isUserReady(user_id)
            .map_err(|status| format!("query Native OBB user readiness: {status:?}"))
    }

    fn start_restore(
        &self,
        connection_generation: u64,
        request: ObbRestoreWireRequest,
        input: ParcelFileDescriptor,
        terminal: ObbWireTerminal,
    ) -> Result<(), String> {
        let (generation, service_uid, endpoint) = self.snapshot()?;
        if generation != connection_generation {
            return Err("Native OBB service generation changed before restore submit".to_owned());
        }
        let wire = NativeObbRestoreRequest {
            r#operationId: i64::try_from(request.operation_id)
                .map_err(|_| "OBB operation ID exceeds Android long".to_owned())?,
            r#userId: request.user_id,
            r#packageName: request.package_name,
            r#fileSize: i64::try_from(request.file_size)
                .map_err(|_| "OBB file size exceeds Android long".to_owned())?,
            r#fileType: match request.file_type {
                ObbFileType::File => 1,
                ObbFileType::Directory => 2,
            },
            r#relativePath: request.relative_path,
            r#mode: i64::try_from(request.mode)
                .map_err(|_| "OBB mode exceeds Android long".to_owned())?,
            r#modifiedTimeSeconds: i64::try_from(request.modified_time_seconds)
                .map_err(|_| "OBB mtime exceeds Android long".to_owned())?,
        };
        let callback = BnNativeObbOperationCallback::new_binder(
            GeneratedOperationCallback {
                expected_uid: service_uid,
                user_id: request.user_id,
                operation_id: request.operation_id,
                terminal,
                completed: Mutex::new(false),
            },
            BinderFeatures::default(),
        );
        endpoint
            .r#restoreObbFile(&wire, &input, &callback)
            .map_err(|status| format!("submit Native OBB restore: {status:?}"))
    }

    fn start_backup(
        &self,
        connection_generation: u64,
        request: ObbBackupRequest,
        output: ParcelFileDescriptor,
        terminal: ObbWireTerminal,
    ) -> Result<(), String> {
        let (generation, service_uid, endpoint) = self.snapshot()?;
        if generation != connection_generation {
            return Err("Native OBB service generation changed before backup submit".to_owned());
        }
        let operation_id = i64::try_from(request.operation_id)
            .map_err(|_| "OBB operation ID exceeds Android long".to_owned())?;
        let wire = NativeObbBackupRequest {
            r#operationId: operation_id,
            r#userId: request.user_id,
            r#packageName: request.package_name,
        };
        let callback = BnNativeObbOperationCallback::new_binder(
            GeneratedOperationCallback {
                expected_uid: service_uid,
                user_id: request.user_id,
                operation_id: request.operation_id,
                terminal,
                completed: Mutex::new(false),
            },
            BinderFeatures::default(),
        );
        endpoint
            .r#backupObbs(&wire, &output, &callback)
            .map_err(|status| format!("submit Native OBB backup: {status:?}"))
    }

    fn cancel_operation(
        &self,
        user_id: i32,
        operation_id: u64,
        reason: ObbTerminalStatus,
    ) -> Result<(), String> {
        let (_, _, endpoint) = self.snapshot()?;
        endpoint
            .r#cancelOperation(
                user_id,
                i64::try_from(operation_id)
                    .map_err(|_| "OBB operation ID exceeds Android long".to_owned())?,
                terminal_to_wire(reason),
            )
            .map_err(|status| format!("cancel Native OBB operation: {status:?}"))
    }

    fn stop_user(&self, user_id: i32) -> Result<(), String> {
        let (_, _, endpoint) = self.snapshot()?;
        endpoint
            .r#stopUser(user_id)
            .map_err(|status| format!("stop Native OBB user: {status:?}"))
    }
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

fn terminal_from_wire(status: i32) -> ObbTerminalStatus {
    match status {
        0 => ObbTerminalStatus::Success,
        -1 => ObbTerminalStatus::InvalidRequest,
        -2 => ObbTerminalStatus::PermissionDenied,
        -3 => ObbTerminalStatus::PackageUnavailable,
        -4 => ObbTerminalStatus::StorageUnavailable,
        -5 => ObbTerminalStatus::IoFailure,
        -6 => ObbTerminalStatus::Cancelled,
        -7 => ObbTerminalStatus::TimedOut,
        -8 => ObbTerminalStatus::BinderDied,
        -9 => ObbTerminalStatus::UserStopped,
        _ => ObbTerminalStatus::IoFailure,
    }
}
