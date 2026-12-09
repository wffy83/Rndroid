// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RoleUserState's adapter to the process-shared Android `BackgroundThread`.
//!
//! Each user owns a distinct private Handler identity on the one `android.bg` MessageQueue. The
//! adapter adds no thread and does not own or quit the shared Looper.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_role_runtime;
#[cfg(not(native_services_image))]
extern crate native_permission_foreground_thread;
#[cfg(not(native_services_image))]
extern crate native_role_state;

pub mod service;

#[cfg(target_os = "android")]
use native_framework::native_background_thread::BackgroundThread;
#[cfg(not(target_os = "android"))]
use native_background_thread::BackgroundThread;
use native_handler_runtime::{CallbackFailure, Handler, MessageOptions, TypedEventDispatcher, TypedHandler};
use crate::native_role_state::{
    LegacyRoleStateSource, RoleHolderMutation, RoleRecord, RoleUserState, RoleUserStateError,
    RoleUserStateLoadError, RoleUserStateMutation, RolesFiles,
};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// Android 14 `RoleUserState.WRITE_DELAY_MILLIS`.
pub const WRITE_DELAY_MILLIS: u64 = 200;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RoleRuntimeDiagnostic {
    WriteQueueRejected,
    MainWriteFailed(String),
    ReserveCopyFailed(String),
    FsVerityFailed(String),
}

/// Callback invoked outside RoleUserState's lock after a real holder-set change.
pub trait RoleHoldersChangedCallback: Send + Sync + 'static {
    fn on_role_holders_changed(&self, role_name: &str, user_id: u32) -> Result<(), CallbackFailure>;
}

impl<F> RoleHoldersChangedCallback for F
where
    F: Fn(&str, u32) -> Result<(), CallbackFailure> + Send + Sync + 'static,
{
    fn on_role_holders_changed(&self, role_name: &str, user_id: u32) -> Result<(), CallbackFailure> {
        self(role_name, user_id)
    }
}

#[derive(Clone, Copy)]
enum RoleBackgroundEvent {
    WriteFile,
}

struct RoleRuntimeShared {
    state: Arc<RoleUserState>,
    files: RolesFiles,
    callback: Arc<dyn RoleHoldersChangedCallback>,
    diagnostics: Mutex<Vec<RoleRuntimeDiagnostic>>,
}

struct RoleBackgroundDispatcher {
    shared: Weak<RoleRuntimeShared>,
}

impl TypedEventDispatcher<RoleBackgroundEvent> for RoleBackgroundDispatcher {
    fn dispatch(&self, event: RoleBackgroundEvent) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        match event {
            RoleBackgroundEvent::WriteFile => {
                let Some(snapshot) = shared.state.prepare_write() else {
                    return;
                };
                match shared.files.write(&snapshot) {
                    Ok(report) => {
                        let mut diagnostics = lock_unpoisoned(&shared.diagnostics);
                        if let Some(error) = report.reserve_copy_error() {
                            diagnostics
                                .push(RoleRuntimeDiagnostic::ReserveCopyFailed(error.to_owned()));
                        }
                        if let Some(error) = report.fsverity_error() {
                            diagnostics
                                .push(RoleRuntimeDiagnostic::FsVerityFailed(error.to_owned()));
                        }
                    }
                    Err(error) => lock_unpoisoned(&shared.diagnostics)
                        .push(RoleRuntimeDiagnostic::MainWriteFailed(error.to_string())),
                }
            }
        }
    }
}

/// Complete per-user Role state plus its private `android.bg` Handler.
pub struct RoleUserStateRuntime {
    shared: Arc<RoleRuntimeShared>,
    write_handler: TypedHandler<RoleBackgroundEvent>,
    write_delay_millis: u64,
}

impl RoleUserStateRuntime {
    /// Attaches to the process singleton constructed by ActivityManagerService.
    pub fn load(
        user_id: u32,
        files: RolesFiles,
        legacy_source: &dyn LegacyRoleStateSource,
        bypassing_role_qualification: bool,
        background_thread: &BackgroundThread,
        callback: Arc<dyn RoleHoldersChangedCallback>,
    ) -> Result<Self, RoleUserStateLoadError> {
        Self::load_on_handler(
            user_id,
            files,
            legacy_source,
            bypassing_role_qualification,
            &background_thread.handler(),
            callback,
            WRITE_DELAY_MILLIS,
        )
    }

    #[doc(hidden)]
    pub fn load_on_handler(
        user_id: u32,
        files: RolesFiles,
        legacy_source: &dyn LegacyRoleStateSource,
        bypassing_role_qualification: bool,
        background_handler: &Handler,
        callback: Arc<dyn RoleHoldersChangedCallback>,
        write_delay_millis: u64,
    ) -> Result<Self, RoleUserStateLoadError> {
        let loaded =
            RoleUserState::load(user_id, &files, legacy_source, bypassing_role_qualification)?;
        let shared = Arc::new(RoleRuntimeShared {
            state: Arc::new(loaded.state),
            files,
            callback,
            diagnostics: Mutex::new(Vec::new()),
        });
        // RoleUserState constructs `new Handler(BackgroundThread.get().getLooper())`: this is a
        // distinct, non-shared Handler identity on the existing android.bg queue.
        let private_handler = background_handler.create_handler(false, false);
        let write_handler = private_handler.typed(Arc::new(RoleBackgroundDispatcher {
            shared: Arc::downgrade(&shared),
        }));
        let runtime = Self {
            shared,
            write_handler,
            write_delay_millis,
        };
        if loaded.schedule_initial_write {
            runtime.enqueue_write();
        }
        Ok(runtime)
    }

    pub fn state(&self) -> Arc<RoleUserState> {
        Arc::clone(&self.shared.state)
    }

    pub fn version(&self) -> i32 {
        self.shared.state.version()
    }

    pub fn set_version(&self, version: i32) -> RoleUserStateMutation {
        let mutation = self.shared.state.set_version(version);
        self.schedule_mutation(mutation);
        mutation
    }

    pub fn packages_hash(&self) -> Option<String> {
        self.shared.state.packages_hash()
    }

    pub fn set_packages_hash(&self, packages_hash: Option<String>) -> RoleUserStateMutation {
        let mutation = self.shared.state.set_packages_hash(packages_hash);
        self.schedule_mutation(mutation);
        mutation
    }

    pub fn is_bypassing_role_qualification(&self) -> bool {
        self.shared.state.is_bypassing_role_qualification()
    }

    pub fn set_bypassing_role_qualification(&self, bypassing: bool) -> RoleUserStateMutation {
        let mutation = self
            .shared
            .state
            .set_bypassing_role_qualification(bypassing);
        self.schedule_mutation(mutation);
        mutation
    }

    pub fn is_role_available(&self, role_name: &str) -> bool {
        self.shared.state.is_role_available(role_name)
    }

    pub fn role_holders(&self, role_name: &str) -> Option<Vec<String>> {
        self.shared.state.role_holders(role_name)
    }

    /// Returns the first `ArraySet.valueAt(0)` holder without cloning a complete snapshot.
    pub fn first_role_holder(&self, role_name: &str) -> Option<String> {
        self.shared.state.first_role_holder(role_name)
    }

    pub fn add_role_name(&self, role_name: impl Into<String>) -> RoleUserStateMutation {
        let mutation = self.shared.state.add_role_name(role_name);
        self.schedule_mutation(mutation);
        mutation
    }

    pub fn set_role_names(&self, role_names: &[String]) -> RoleUserStateMutation {
        let mutation = self.shared.state.set_role_names(role_names);
        self.schedule_mutation(mutation);
        mutation
    }

    pub fn add_role_holder(&self, role_name: &str, package_name: &str) -> Result<RoleHolderMutation, CallbackFailure> {
        let mutation = self.shared.state.add_role_holder(role_name, package_name);
        self.schedule_holder_mutation(mutation);
        if mutation.notify_holders_changed {
            self.shared
                .callback
                .on_role_holders_changed(role_name, self.shared.state.user_id())?;
        }
        Ok(mutation)
    }

    pub fn remove_role_holder(&self, role_name: &str, package_name: &str) -> Result<RoleHolderMutation, CallbackFailure> {
        let mutation = self
            .shared
            .state
            .remove_role_holder(role_name, package_name);
        self.schedule_holder_mutation(mutation);
        if mutation.notify_holders_changed {
            self.shared
                .callback
                .on_role_holders_changed(role_name, self.shared.state.user_id())?;
        }
        Ok(mutation)
    }

    pub fn held_roles(&self, package_name: &str) -> Vec<String> {
        self.shared.state.held_roles(package_name)
    }

    pub fn roles_and_holders(&self) -> Vec<RoleRecord> {
        self.shared.state.roles_and_holders()
    }

    /// Cancels this user's private Handler messages and deletes both role files. The shared
    /// BackgroundThread remains owned by ActivityManagerService.
    pub fn destroy(&self) -> Result<(), RoleUserStateError> {
        self.shared.state.destroy_with(|| {
            let _ = self
                .write_handler
                .handler()
                .remove_callbacks_and_messages(None);
            self.shared.files.delete();
        })
    }

    pub fn drain_diagnostics(&self) -> Vec<RoleRuntimeDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.shared.diagnostics))
    }

    fn schedule_mutation(&self, mutation: RoleUserStateMutation) {
        if mutation.schedule_write {
            self.enqueue_write();
        }
    }

    fn schedule_holder_mutation(&self, mutation: RoleHolderMutation) {
        if mutation.schedule_write {
            self.enqueue_write();
        }
    }

    fn enqueue_write(&self) {
        if self
            .write_handler
            .send_delayed(
                RoleBackgroundEvent::WriteFile,
                self.write_delay_millis,
                MessageOptions::default(),
            )
            .is_err()
        {
            lock_unpoisoned(&self.shared.diagnostics)
                .push(RoleRuntimeDiagnostic::WriteQueueRejected);
        }
    }
}

impl fmt::Debug for RoleUserStateRuntime {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RoleUserStateRuntime")
            .field("user_id", &self.shared.state.user_id())
            .field("write_delay_millis", &self.write_delay_millis)
            .finish_non_exhaustive()
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
