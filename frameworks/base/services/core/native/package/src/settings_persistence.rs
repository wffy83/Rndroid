// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageManager's coalesced global-settings writer.
//!
//! The owner has a distinct typed Handler identity and token on API-34's `PackageHandler`, backed
//! by the `PackageManager` ServiceThread. This preserves PMS main-owner ordering without creating
//! a replacement worker thread.

use super::restrictions_persistence::PackageRestrictionsPersistence;
use super::shutdown::PackageListPersistence;
use super::PackageLegacyPermissionsSource;
use super::{PackageMutationLock, PackageSnapshot};
use super::{
    PackageDomainVerificationSettingsFragments, PackageDomainVerificationSettingsParticipant,
};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::{
    Handler, HandlerError, MessageOptions, ObjectToken, TypedEventDispatcher, TypedHandler,
};
use crate::native_user_client::UserSnapshotAuthority;
use crate::native_package_state::package_list::JournalFailure;
use native_framework::native_handler_runtime::CallbackFailure;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock, Weak};

const WRITE_SETTINGS: i32 = 13;
const WRITE_SETTINGS_DELAY_MILLIS: u64 = 10_000;

/// Settings.RuntimePermissionPersistence's existing asynchronous per-user entry.
pub(crate) trait RuntimePermissionsWriter: Send + Sync {
    fn schedule(&self, user_id: u32) -> Result<(), String>;
    fn write_sync(&self, user_id: u32) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    fn ensure_recovered(&self, user_id: u32) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    fn cancel_user(&self, user_id: u32) -> Result<(), String>;
}

#[derive(Clone)]
struct DerivedWriters {
    users: UserSnapshotAuthority,
    package_list: PackageListPersistence,
    restrictions: PackageRestrictionsPersistence,
}

#[derive(Clone, Copy)]
enum SettingsEvent {
    WriteSettings,
}

struct SettingsDispatcher {
    inner: Weak<PackageSettingsPersistenceInner>,
}

impl TypedEventDispatcher<SettingsEvent> for SettingsDispatcher {
    fn dispatch(&self, event: SettingsEvent) {
        self.try_dispatch(event).expect("PackageHandler settings failure");
    }
    fn try_dispatch(&self, event: SettingsEvent) -> Result<(), CallbackFailure> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(());
        };
        match event {
            SettingsEvent::WriteSettings => {
                let result = inner.prepare_write().map_err(JournalFailure::from).and_then(|fragments| {
                    inner
                        .mutation_lock
                        .with_lock(|| inner.write_pending_prepared_locked(&fragments, false))
                });
                if let Err(error) = result {
                    // PackageHandler logs the delayed write failure after the request has already
                    // returned. Do not publish an invented success/failure callback to Permission.
                    match error {
                        JournalFailure::Original(error) => return Err(error),
                        JournalFailure::Diagnostic(error) => log::error!("unable to write delayed Package settings: {error}"),
                    }
                }
            }
        }
        Ok(())
    }
}

struct PackageSettingsPersistenceInner {
    snapshot: Weak<RwLock<PackageSnapshot>>,
    mutation_lock: PackageMutationLock,
    system_dir: PathBuf,
    events: TypedHandler<SettingsEvent>,
    owner_token: ObjectToken,
    domain_verification: Arc<dyn PackageDomainVerificationSettingsParticipant>,
    legacy_permissions: Mutex<Option<Arc<dyn PackageLegacyPermissionsSource>>>,
    derived_writers: Mutex<Option<DerivedWriters>>,
    runtime_permissions: Mutex<Option<Weak<dyn RuntimePermissionsWriter>>>,
    kernel_mapping_directory: Option<PathBuf>,
}

impl PackageSettingsPersistenceInner {
    fn prepare_write(&self) -> Result<PackageDomainVerificationSettingsFragments, String> {
        // DomainVerification snapshots its authority before Package takes the PMS/Settings lock.
        // The immutable fragments are then committed inside Package's one outer transaction.
        self.domain_verification.package_settings_fragments()
    }

    fn write_prepared_locked(
        &self,
        domain_fragments: &PackageDomainVerificationSettingsFragments,
        sync_restrictions: bool,
    ) -> Result<(), JournalFailure> {
        let source = self
            .legacy_permissions
            .lock()
            .map_err(|_| "Package legacy permission source lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Permission legacy settings source is not attached".to_owned())?;
        // PMS holds its mutation lock here; the two Permission registry reads deliberately
        // take separate Permission locks, in original definitions-then-trees order.
        let permissions = source.legacy_permissions(false)?;
        let trees = source.legacy_permissions(true)?;
        let snapshot = self
            .snapshot
            .upgrade()
            .ok_or_else(|| "Package snapshot authority was released".to_owned())?;
        let mut snapshot = snapshot
            .write()
            .map_err(|_| "Package snapshot write lock poisoned".to_owned())?;
        snapshot
            .settings
            .replace_legacy_permissions(&permissions, &trees);
        #[cfg(target_os = "android")]
        let commit_logger =
            native_framework::SystemConfigFileCommitEventLogger::new(
                "package".to_owned(),
            );
        #[cfg(target_os = "android")]
        commit_logger.on_start_write();
        let write = snapshot
            .settings
            .write_reported_with_domain_verification(&self.system_dir, domain_fragments, |_error| {
                #[cfg(target_os = "android")]
                native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "PackageManager",
                    "Unable to write package manager settings, current changes will be lost at reboot",
                    Some(&_error.to_string()));
                #[cfg(not(target_os = "android"))]
                log::error!("Unable to write package manager settings: {_error}");
            });
        drop(snapshot);
        let outcome = match write {
            Ok(outcome) => outcome,
            // Settings catches IOException after reporting and rolling back. It does not
            // undo live Permission state or run the derived tail after a failed global write.
            Err(_) => return Ok(()),
        };
        if let Some(error) = outcome.reserve_copy_error {
            log::error!("{error}");
        }
        if let Some(error) = outcome.integrity_error {
            log::error!("{error}");
        }
        // Settings samples this path's existence at construction; absent kernel mapping is a
        // genuine original branch, not a readiness gate for the other derived writes.
        if let Some(path) = &self.kernel_mapping_directory {
            return Err(format!(
                "Settings kernel mapping at {} is not implemented",
                path.display()
            ).into());
        }
        let derived = self
            .derived_writers
            .lock()
            .map_err(|_| "Package derived writers lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "Package derived Settings writers are not attached".to_owned())?;
        // writePackageListLPrInternal catches I/O failure and continues with restrictions.
        // Non-I/O authority failures must not be silently treated as a successful projection.
        derived.package_list.write_now()?;
        let user_ids = {
            let _identity = BinderCallingIdentity::clear();
            derived.users.queried_user_ids(false, false)?
        };
        if sync_restrictions {
            derived.restrictions.write_all_sync_locked(&user_ids)?;
        } else {
            for user_id in user_ids {
                derived.restrictions.schedule_user_write(user_id)?;
            }
        }
        let runtime = self
            .runtime_permissions
            .lock()
            .map_err(|_| "Package runtime writer lock poisoned".to_owned())?
            .as_ref()
            .and_then(Weak::upgrade)
            .ok_or_else(|| {
                "Package runtime permission writer was released or not attached".to_owned()
            })?;
        for user_id in derived.users.get_user_ids()? {
            runtime.schedule(user_id)?;
        }
        #[cfg(target_os = "android")]
        commit_logger.on_finish_write();
        Ok(())
    }

    fn write_now(&self) -> Result<(), JournalFailure> {
        let domain_fragments = self.prepare_write()?;
        self.mutation_lock
            .with_lock(|| self.write_prepared_locked(&domain_fragments, false))
    }

    /// PMS.writeSettings(sync), used by PackageHandler and shutdown. This is not
    /// PackageManagerInternal.writeSettings(async=false), which preserves queued writes.
    fn write_pending_prepared_locked(
        &self,
        domain_fragments: &PackageDomainVerificationSettingsFragments,
        sync_restrictions: bool,
    ) -> Result<(), JournalFailure> {
        self.events
            .handler()
            .remove_messages_with_token(WRITE_SETTINGS, Some(self.owner_token))
            .map_err(|error| {
                format!("PackageHandler rejected Package settings cancellation: {error}")
            })?;
        let restrictions = self
            .derived_writers
            .lock()
            .map_err(|_| "Package derived writers lock poisoned".to_owned())?
            .as_ref()
            .map(|derived| derived.restrictions.clone())
            .ok_or_else(|| "Package derived Settings writers are not attached".to_owned())?;
        restrictions.cancel_pending_write()?;
        self.write_prepared_locked(domain_fragments, sync_restrictions)?;
        // Also clear after a reported global IOException: Settings catches that exception
        // and returns normally. Immediate per-user Settings tasks are a separate queue.
        restrictions.clear_dirty_users();
        Ok(())
    }
}

/// Cloneable Package-owned global-settings persistence endpoint.
#[derive(Clone)]
pub(crate) struct PackageSettingsPersistence {
    inner: Arc<PackageSettingsPersistenceInner>,
}

impl PackageSettingsPersistence {
    pub(crate) fn new(
        snapshot: &Arc<RwLock<PackageSnapshot>>,
        mutation_lock: PackageMutationLock,
        background_handler: &Handler,
        system_dir: impl AsRef<Path>,
        domain_verification: Arc<dyn PackageDomainVerificationSettingsParticipant>,
    ) -> Result<Self, String> {
        let system_dir = system_dir.as_ref();
        if system_dir.as_os_str().is_empty() {
            return Err("Package settings system directory is empty".to_owned());
        }
        let inner = Arc::new_cyclic(|weak| PackageSettingsPersistenceInner {
            snapshot: Arc::downgrade(snapshot),
            mutation_lock,
            system_dir: system_dir.to_path_buf(),
            events: background_handler.typed(Arc::new(SettingsDispatcher {
                inner: weak.clone(),
            })),
            owner_token: ObjectToken::new(),
            domain_verification,
            legacy_permissions: Mutex::new(None),
            derived_writers: Mutex::new(None),
            runtime_permissions: Mutex::new(None),
            kernel_mapping_directory: Path::new("/config/sdcardfs")
                .exists()
                .then(|| PathBuf::from("/config/sdcardfs")),
        });
        Ok(Self { inner })
    }

    pub(crate) fn write(&self, async_write: bool) -> Result<(), JournalFailure> {
        if !async_write {
            return self.inner.write_now();
        }
        self.schedule_write().map_err(Into::into)
    }

    pub(crate) fn schedule_write(&self) -> Result<(), String> {
        self.inner.mutation_lock.with_lock(|| {
            if self
                .inner
                .events
                .handler()
                .has_messages(WRITE_SETTINGS, Some(self.inner.owner_token))
            {
                return Ok(());
            }
            match self.inner.events.send_delayed(
                SettingsEvent::WriteSettings,
                WRITE_SETTINGS_DELAY_MILLIS,
                MessageOptions {
                    what: WRITE_SETTINGS,
                    object_token: Some(self.inner.owner_token),
                    ..MessageOptions::default()
                },
            ) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                Err(error) => Err(format!(
                    "PackageHandler rejected Package settings write: {error}"
                )),
            }
        })
    }

    pub(crate) fn attach_legacy_permissions_source(
        &self,
        source: Arc<dyn PackageLegacyPermissionsSource>,
    ) -> Result<(), String> {
        let mut slot = self
            .inner
            .legacy_permissions
            .lock()
            .map_err(|_| "Package legacy permission source lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("Package legacy permission source already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    pub(crate) fn attach_derived_writers(
        &self,
        users: UserSnapshotAuthority,
        package_list: PackageListPersistence,
        restrictions: PackageRestrictionsPersistence,
    ) -> Result<(), String> {
        let mut slot = self
            .inner
            .derived_writers
            .lock()
            .map_err(|_| "Package derived writers lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("Package derived writers already attached".to_owned());
        }
        *slot = Some(DerivedWriters {
            users,
            package_list,
            restrictions,
        });
        Ok(())
    }

    pub(crate) fn attach_runtime_permissions(
        &self,
        source: &Arc<dyn RuntimePermissionsWriter>,
    ) -> Result<(), String> {
        let mut slot = self
            .inner
            .runtime_permissions
            .lock()
            .map_err(|_| "Package runtime writer lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("Package runtime writer already attached".to_owned());
        }
        *slot = Some(Arc::downgrade(source));
        Ok(())
    }

    pub(crate) fn ensure_ready(&self) -> Result<(), String> {
        self.inner
            .snapshot
            .upgrade()
            .ok_or_else(|| "Package snapshot authority was released".to_owned())?;
        self.inner.prepare_write().map(|_| ())
    }

    pub(crate) fn runtime_permissions_writer(
        &self,
    ) -> Result<Arc<dyn RuntimePermissionsWriter>, String> {
        self.inner
            .runtime_permissions
            .lock()
            .map_err(|_| "Package runtime writer lock poisoned".to_owned())?
            .as_ref()
            .and_then(Weak::upgrade)
            .ok_or_else(|| "Package runtime permissions writer is not attached".to_owned())
    }

    pub(crate) fn prepare_shutdown_write(
        &self,
    ) -> Result<PackageDomainVerificationSettingsFragments, String> {
        self.inner.prepare_write()
    }

    pub(crate) fn has_pending_write(&self) -> bool {
        self.inner
            .events
            .handler()
            .has_messages(WRITE_SETTINGS, Some(self.inner.owner_token))
    }

    /// Shutdown's PMS.writeSettings(sync=true), with the PMS mutation lock already held.
    pub(crate) fn write_prepared_locked(
        &self,
        domain_fragments: &PackageDomainVerificationSettingsFragments,
    ) -> Result<(), JournalFailure> {
        self.inner
            .write_pending_prepared_locked(domain_fragments, true)
    }
}
