// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageManager's per-user package-restrictions writer.
//!
//! Android 14 coalesces dirty users for ten seconds on the Package-owned `PackageManagerBg`
//! Handler, consumes dirty user IDs under PackageManager's outer mutation monitor, and serializes
//! live state under that monitor between resilient startWrite and finishWrite. Settings posts
//! immediate per-user writes on the
//! same Handler. This module owns only those Package-local queues, not another executor.

use super::{PackageMutationLock, PackageSnapshot};
use native_framework::native_handler_runtime::{
    Handler, MessageOptions, ObjectToken, TypedEventDispatcher, TypedHandler,
};
use crate::native_package_state::resilient::ResilientFileSet;
use crate::native_package_state::user_state::PackageUserStateRegistry;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, Weak};

const WRITE_DIRTY_PACKAGE_RESTRICTIONS: i32 = 14;
const WRITE_USER_PACKAGE_RESTRICTIONS: i32 = 30;
const WRITE_SETTINGS_DELAY_MILLIS: u64 = 10_000;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Copy)]
enum RestrictionsEvent {
    WriteDirtyUsers,
    WriteUser { user_id: u32, start_time: u64 },
}

struct RestrictionsDispatcher {
    inner: Weak<RestrictionsPersistenceInner>,
}

impl TypedEventDispatcher<RestrictionsEvent> for RestrictionsDispatcher {
    fn dispatch(&self, event: RestrictionsEvent) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        match event {
            RestrictionsEvent::WriteDirtyUsers => inner.write_pending_restrictions(),
            RestrictionsEvent::WriteUser {
                user_id,
                start_time,
            } => {
                if let Err(error) = inner.write_user_restrictions(user_id, false, start_time) {
                    log::error!(
                        "unable to write package restrictions for Android user {user_id}: {error}"
                    );
                }
            }
        }
    }
}

struct RestrictionsPersistenceInner {
    snapshot: Weak<RwLock<PackageSnapshot>>,
    mutation_lock: PackageMutationLock,
    system_dir: PathBuf,
    dirty_users: Mutex<BTreeSet<u32>>,
    pending_user_writes: Mutex<BTreeMap<u32, i32>>,
    events: TypedHandler<RestrictionsEvent>,
    owner_token: ObjectToken,
}

impl RestrictionsPersistenceInner {
    fn write_user_restrictions(
        &self,
        user_id: u32,
        sync: bool,
        start_time: u64,
    ) -> Result<(), String> {
        let files = ResilientFileSet::package_restrictions(&self.system_dir, user_id);
        let mut write = {
            // AOSP holds mPackageRestrictionsLock across pending-count consumption AND
            // startWrite, then releases it before taking the PMS serialization lock.
            let mut pending = lock_unpoisoned(&self.pending_user_writes);
            if !sync {
                let remaining = pending.get(&user_id).copied().unwrap_or(0).wrapping_sub(1);
                if remaining < 0 {
                    log::info!("Cancel writing package restrictions for user={user_id}");
                    return Ok(());
                }
                pending.insert(user_id, remaining);
            }
            match files.start_write_with_error_reporter(0o660, report_restrictions_io) {
                Ok(write) => write,
                // Settings catches IOException without failing the invoking Permission
                // operation or continuing to commit-event reporting.
                Err(_) => return Ok(()),
            }
        };
        let serialized = self.mutation_lock.with_lock(|| {
            let snapshot = self
                .snapshot
                .upgrade()
                .ok_or_else(|| "Package snapshot authority was released".to_owned())?;
            let snapshot = snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            // PackageSetting.readUserState defaults each missing user record. This temporary
            // empty carrier is that original default, not a second User/Package authority.
            let defaults = PackageUserStateRegistry::default();
            let registry = snapshot.user_states.registry(user_id).unwrap_or(&defaults);
            // Read live state here, not a clone taken while consuming the dirty-user set.
            Ok::<_, String>(
                registry.write_abx_for_packages(
                    write.output(),
                    snapshot
                        .settings
                        .packages_in_array_map_order()
                        .map(|(name, _)| name),
                ),
            )
        })?;
        if let Err(error) = serialized {
            report_restrictions_io(&error);
            write.fail();
            return Ok(());
        }
        // The inner PMS lock is no longer held. A synchronous shutdown caller still retains
        // its original outer PMS lock, just as reentrant synchronized(mLock) does in AOSP.
        let outcome = match write.finish_with_error_reporter(report_restrictions_io) {
            Ok(outcome) => outcome,
            Err(_) => return Ok(()),
        };
        if let Some(error) = outcome.reserve_copy_error {
            log::error!("{error}");
        }
        if let Some(error) = outcome.integrity_error {
            log::error!("{error}");
        }
        #[cfg(target_os = "android")]
        {
            let event =
                native_framework::SystemConfigFileCommitEventLogger::new(
                    format!("package-user-{user_id}"),
                );
            event.set_start_time(start_time as i64);
            event.on_finish_write();
        }
        #[cfg(not(target_os = "android"))]
        let _ = start_time;
        Ok(())
    }

    fn write_pending_restrictions(&self) {
        let dirty_users = self.mutation_lock.with_lock(|| {
            let _ = self.events.handler().remove_messages_with_token(
                WRITE_DIRTY_PACKAGE_RESTRICTIONS,
                Some(self.owner_token),
            );
            std::mem::take(&mut *lock_unpoisoned(&self.dirty_users))
        });
        let start_time = native_framework::native_handler_runtime::uptime_millis();
        for user_id in dirty_users {
            if let Err(error) = self.write_user_restrictions(user_id, true, start_time) {
                log::error!(
                    "unable to write package restrictions for Android user {user_id}: {error}"
                );
            }
        }
    }
}

fn report_restrictions_io(_error: &std::io::Error) {
    #[cfg(target_os = "android")]
    native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "PackageManager",
        "Unable to write package manager package restrictions,  current changes will be lost at reboot",
        Some(&_error.to_string()));
    #[cfg(not(target_os = "android"))]
    log::error!("Unable to write package manager package restrictions: {_error}");
}

/// Cloneable handle attached to every Package snapshot consumer.
#[derive(Clone)]
pub(crate) struct PackageRestrictionsPersistence {
    inner: Arc<RestrictionsPersistenceInner>,
}

impl PackageRestrictionsPersistence {
    pub(crate) fn new(
        snapshot: &Arc<RwLock<PackageSnapshot>>,
        mutation_lock: PackageMutationLock,
        background_handler: &Handler,
        system_dir: impl AsRef<Path>,
    ) -> Result<Self, String> {
        let system_dir = system_dir.as_ref();
        if system_dir.as_os_str().is_empty() {
            return Err("Package restrictions system directory is empty".to_owned());
        }
        let inner = Arc::new_cyclic(|weak| RestrictionsPersistenceInner {
            snapshot: Arc::downgrade(snapshot),
            mutation_lock,
            system_dir: system_dir.to_path_buf(),
            dirty_users: Mutex::new(BTreeSet::new()),
            pending_user_writes: Mutex::new(BTreeMap::new()),
            events: background_handler.typed(Arc::new(RestrictionsDispatcher {
                inner: weak.clone(),
            })),
            owner_token: ObjectToken::new(),
        });
        Ok(Self { inner })
    }

    pub(crate) fn schedule(&self, user_id: u32) -> Result<(), String> {
        let mut dirty_users = lock_unpoisoned(&self.inner.dirty_users);
        dirty_users.insert(user_id);
        if self.inner.events.handler().has_messages(
            WRITE_DIRTY_PACKAGE_RESTRICTIONS,
            Some(self.inner.owner_token),
        ) {
            return Ok(());
        }
        self.inner
            .events
            .send_delayed(
                RestrictionsEvent::WriteDirtyUsers,
                WRITE_SETTINGS_DELAY_MILLIS,
                MessageOptions {
                    what: WRITE_DIRTY_PACKAGE_RESTRICTIONS,
                    object_token: Some(self.inner.owner_token),
                    ..MessageOptions::default()
                },
            )
            .map_err(|error| {
                format!("PackageManagerBg rejected package-restrictions write: {error}")
            })
    }

    // PMS.scheduleWritePackageRestrictions does its cache invalidation and live user check
    // before reaching this original mDirtyUsers fragment. Its monitor is not held across the
    // Handler operations, and the original ignored false enqueue result retains the dirty row.
    pub(crate) fn mark_user_dirty_and_schedule(
        &self,
        user_id: u32,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        lock_unpoisoned(&self.inner.dirty_users).insert(user_id);
        if self.inner.events.handler().has_messages(
            WRITE_DIRTY_PACKAGE_RESTRICTIONS,
            Some(self.inner.owner_token),
        ) {
            return Ok(());
        }
        original_send_result(self.inner.events.send_delayed(
            RestrictionsEvent::WriteDirtyUsers,
            WRITE_SETTINGS_DELAY_MILLIS,
            MessageOptions {
                what: WRITE_DIRTY_PACKAGE_RESTRICTIONS,
                object_token: Some(self.inner.owner_token),
                ..MessageOptions::default()
            },
        ))
    }

    // The enabled-setting SYNCHRONOUS flag invokes Settings.writePackageRestrictionsLPr
    // (the original immediate Handler post), then consumes this user's PMS dirty mark.
    // It does not synchronously flush every user or undo the pending counter on QueueClosed.
    pub(crate) fn flush_user_locked(
        &self,
        user_id: u32,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // Settings.writePackageRestrictionsLPr calls invalidatePackageCache before the
        // clock, pending counter or Handler post. Each error retains the already committed
        // preceding cache operation and prevents those later writes.
        native_framework::native_package_framework_cache::invalidate_package_info_cache_original()?;
        native_framework::native_compat_changes_client::invalidate()
            .map_err(native_framework::native_property_invalidated_cache::property_write_failure)?;
        {
            let snapshot = self.inner.snapshot.upgrade().ok_or_else(||
                native_framework::native_handler_runtime::CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Unsupported,
                        "Settings live Package authority was released")))?;
            snapshot.read().unwrap_or_else(|poisoned| poisoned.into_inner())
                .on_computer_state_changed();
        }
        let start_time = native_framework::native_handler_runtime::uptime_millis();
        {
            let mut pending = lock_unpoisoned(&self.inner.pending_user_writes);
            let count = pending.entry(user_id).or_default();
            *count = count.wrapping_add(1);
        }
        original_send_result(self.inner.events.send(
            RestrictionsEvent::WriteUser { user_id, start_time },
            MessageOptions {
                what: WRITE_USER_PACKAGE_RESTRICTIONS,
                object_token: Some(self.inner.owner_token),
                ..MessageOptions::default()
            },
        ))?;
        let mut dirty_users = lock_unpoisoned(&self.inner.dirty_users);
        dirty_users.remove(&user_id);
        if dirty_users.is_empty() {
            self.inner.events.handler().remove_messages_with_token(
                WRITE_DIRTY_PACKAGE_RESTRICTIONS,
                Some(self.inner.owner_token),
            ).map_err(original_handler_failure)?;
        }
        Ok(())
    }

    /// Settings.writePackageRestrictionsLPr(userId): immediate asynchronous work on the same
    /// PackageManagerBg Handler, distinct from PMS's ten-second dirty-user coalescing.
    pub(crate) fn schedule_user_write(&self, user_id: u32) -> Result<(), String> {
        let start_time = native_framework::native_handler_runtime::uptime_millis();
        let mut pending = lock_unpoisoned(&self.inner.pending_user_writes);
        let count = pending.entry(user_id).or_default();
        *count = count
            .checked_add(1)
            .ok_or_else(|| "Package restrictions pending-write overflow".to_owned())?;
        if let Err(error) = self.inner.events.send(
            RestrictionsEvent::WriteUser {
                user_id,
                start_time,
            },
            MessageOptions {
                what: WRITE_USER_PACKAGE_RESTRICTIONS,
                object_token: Some(self.inner.owner_token),
                ..MessageOptions::default()
            },
        ) {
            *count -= 1;
            return Err(format!(
                "PackageManagerBg rejected user restrictions write: {error}"
            ));
        }
        Ok(())
    }

    pub(crate) fn ensure_ready(&self) -> Result<(), String> {
        self.inner
            .snapshot
            .upgrade()
            .ok_or_else(|| "Package snapshot authority was released".to_owned())?;
        Ok(())
    }

    pub(crate) fn has_pending_write(&self) -> bool {
        self.inner.events.handler().has_messages(
            WRITE_DIRTY_PACKAGE_RESTRICTIONS,
            Some(self.inner.owner_token),
        )
    }

    pub(crate) fn cancel_pending_write(&self) -> Result<(), String> {
        self.inner
            .events
            .handler()
            .remove_messages_with_token(
                WRITE_DIRTY_PACKAGE_RESTRICTIONS,
                Some(self.inner.owner_token),
            )
            .map(|_| ())
            .map_err(|error| {
                format!("PackageManagerBg rejected restrictions cancellation: {error}")
            })
    }

    /// PMS clears its dirty-user set after the global Settings call returns.
    pub(crate) fn clear_dirty_users(&self) {
        lock_unpoisoned(&self.inner.dirty_users).clear();
    }

    /// Settings cancels immediate per-user tasks and synchronously writes every live user.
    /// PMS's dirty-user set belongs to the enclosing PMS.writeSettings call, not this tail.
    pub(crate) fn write_all_sync_locked(&self, user_ids: &[u32]) -> Result<(), String> {
        lock_unpoisoned(&self.inner.pending_user_writes).clear();
        self.inner
            .events
            .handler()
            .remove_messages_with_token(
                WRITE_USER_PACKAGE_RESTRICTIONS,
                Some(self.inner.owner_token),
            )
            .map_err(|error| {
                format!("PackageManagerBg rejected user restrictions cancellation: {error}")
            })?;

        for &user_id in user_ids {
            self.inner.write_user_restrictions(
                user_id,
                true,
                native_framework::native_handler_runtime::uptime_millis(),
            )?;
        }
        Ok(())
    }
}

fn original_handler_failure(
    error: native_framework::native_handler_runtime::HandlerError,
) -> native_framework::native_handler_runtime::CallbackFailure {
    use native_framework::native_handler_runtime::{CallbackFailure, HandlerError};
    match error {
        HandlerError::CallbackFailed(failure) => failure,
        other => CallbackFailure::new(other),
    }
}

fn original_send_result(
    result: Result<(), native_framework::native_handler_runtime::HandlerError>,
) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    match result {
        Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
        Err(error) => Err(original_handler_failure(error)),
    }
}
