// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production `system_server` composition for Android 14 ShortcutService.
//!
//! The composition attaches to the process-shared `android.bg` and `android.fg` owners supplied
//! by SystemServer and returns its Binder object unpublished.  It defers Shortcut-owned DE
//! configuration/base-state recovery to `PHASE_LOCK_SETTINGS_READY`, matching `initialize()`.
//! Package, User, Role and AMS remain the live authorities for every fact and lifecycle event
//! exposed by the narrow adapters below.

use super::{NativeShortcutService, ShortcutBinderReadiness};
use binder::Strong;
#[cfg(target_os = "android")]
use native_framework::native_background_thread::BackgroundThread;
#[cfg(not(target_os = "android"))]
use native_background_thread::BackgroundThread;
use native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::INativeShortcut::INativeShortcut;
use crate::native_shortcut_state::{
    AppSearchShortcutStore, BitmapCodec, PackageEvent, PackageEventKind, ShortcutAuthority,
    ShortcutEnvironment, ShortcutError, ShortcutFileIntegrity, ShortcutBootHooks,
};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

/// Mandatory production dependencies for ShortcutService.
pub struct NativeShortcutSystemServerDependencies {
    /// Root corresponding to Android's `/data`.
    pub data_root: PathBuf,
    /// Only consumed by actual later operations, not a Native aggregate constructor gate.
    pub shortcut_environment: Option<Arc<dyn ShortcutEnvironment>>,
    pub shortcut_boot: Arc<dyn ShortcutBootHooks>,
    pub app_search: Option<Arc<dyn AppSearchShortcutStore>>,
    pub bitmap_codec: Option<Arc<dyn BitmapCodec>>,
    /// Shared FileIntegrity owner used for per-package/per-launcher fs-verity.
    pub file_integrity: Option<Arc<dyn ShortcutFileIntegrity>>,
    /// The already-created process singleton corresponding to BackgroundThread.get().
    pub background_thread: Arc<BackgroundThread>,
}

/// The unpublished Shortcut Binder. Only the real SystemServer host may register its name.
pub struct NativeShortcutUnpublishedBinders {
    pub shortcut: Strong<dyn INativeShortcut>,
}

#[derive(Default)]
struct Lifecycle {
    package_events_attached: bool,
    user_lifecycle_attached: bool,
    role_listener_attached: bool,
    uid_observer_attached: bool,
    broadcast_receiver_attached: bool,
    shortcut_published: bool,
    lock_settings_ready: bool,
    boot_completed: bool,
    unlocked_users: BTreeSet<u32>,
    shutting_down: bool,
    shutdown: bool,
}

fn lock_lifecycle(lifecycle: &Arc<Mutex<Lifecycle>>) -> Result<MutexGuard<'_, Lifecycle>, String> {
    lifecycle
        .lock()
        .map_err(|_| "Shortcut system_server lifecycle gate is poisoned".to_owned())
}

/// The Binder becomes externally callable as soon as SystemServer registers it.  Keep only the
/// shutdown edge locally; publication itself is not a second readiness authority.
struct ActiveGate {
    lifecycle: Arc<Mutex<Lifecycle>>,
}

impl ShortcutBinderReadiness for ActiveGate {
    fn require_shortcut_active(&self) -> Result<(), ShortcutError> {
        let state = lock_lifecycle(&self.lifecycle).map_err(ShortcutError::IllegalState)?;
        if state.shutting_down || state.shutdown {
            return Err(ShortcutError::IllegalState(
                "ShortcutService is shutting down".to_owned(),
            ));
        }
        Ok(())
    }
}

/// Package-owned event edge. The adapter retains no package snapshot: every operation is
/// projected from Package's committed state and serialized onto Shortcut's `android.bg` Handler.
#[derive(Clone)]
pub struct NativeShortcutPackageAdapter {
    shortcut: Arc<ShortcutAuthority>,
    lifecycle: Arc<Mutex<Lifecycle>>,
}

impl NativeShortcutPackageAdapter {
    pub fn on_package_event(&self, event: PackageEvent) -> Result<(), String> {
        require_attached(
            &self.lifecycle,
            |state| state.package_events_attached,
            "Package events",
        )?;
        match event.kind {
            PackageEventKind::Added
            | PackageEventKind::Removed
            | PackageEventKind::Changed
            | PackageEventKind::DataCleared => self
                .shortcut
                .runtime()
                .map_err(error_string)?
                .post_package_event(
                    event.kind,
                    event.user_id,
                    &event.package_name,
                    event.replacing,
                )
                .map_err(error_string)?,
            _ => {}
        }
        Ok(())
    }
}

/// User/SystemService lifecycle edge over the same Shortcut authority.
#[derive(Clone)]
pub struct NativeShortcutUserAdapter {
    shortcut: Arc<ShortcutAuthority>,
    lifecycle: Arc<Mutex<Lifecycle>>,
}

impl NativeShortcutUserAdapter {
    pub fn on_user_unlocking(&self, user_id: u32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        {
            let boundary = |message| ShortcutError::Dependency(message).into_callback_failure();
            let mut state = lock_lifecycle(&self.lifecycle).map_err(boundary)?;
            require_active_attached(&state, state.user_lifecycle_attached, "User lifecycle")
                .map_err(boundary)?;
            state.unlocked_users.insert(user_id);
        }
        self.shortcut.on_user_unlocked(user_id).map_err(ShortcutError::into_callback_failure)
    }

    pub fn on_user_stopping(&self, user_id: u32) -> Result<(), String> {
        {
            let state = lock_lifecycle(&self.lifecycle)?;
            require_active_attached(&state, state.user_lifecycle_attached, "User lifecycle")?;
        }
        self.shortcut
            .on_user_stopped(user_id)
            .map_err(error_string)?;
        lock_lifecycle(&self.lifecycle)?
            .unlocked_users
            .remove(&user_id);
        Ok(())
    }

    /// Explicit cleanup edge used when User removes CE state rather than merely stopping it.
    pub fn on_user_removed(&self, user_id: u32) -> Result<(), String> {
        {
            let state = lock_lifecycle(&self.lifecycle)?;
            require_active_attached(&state, state.user_lifecycle_attached, "User lifecycle")?;
        }
        self.shortcut
            .on_user_removed(user_id)
            .map_err(error_string)?;
        lock_lifecycle(&self.lifecycle)?
            .unlocked_users
            .remove(&user_id);
        Ok(())
    }
}

/// ActivityManager UID-observer edge used for foreground quota semantics.
#[derive(Clone)]
pub struct NativeShortcutActivityManagerAdapter {
    shortcut: Arc<ShortcutAuthority>,
    lifecycle: Arc<Mutex<Lifecycle>>,
}

impl NativeShortcutActivityManagerAdapter {
    pub fn on_uid_state_changed(&self, uid: u32, process_state: i32) -> Result<(), String> {
        require_attached(
            &self.lifecycle,
            |state| state.uid_observer_attached,
            "AMS UID observer",
        )?;
        self.shortcut
            .runtime()
            .map_err(error_string)?
            .post_uid_state(uid, process_state)
            .map_err(error_string)
    }

    pub fn on_uid_gone(&self, uid: u32, nonexistent_process_state: i32) -> Result<(), String> {
        self.on_uid_state_changed(uid, nonexistent_process_state)
    }
}

/// Role-owned HOME holder callback edge.
#[derive(Clone)]
pub struct NativeShortcutRoleAdapter {
    shortcut: Arc<ShortcutAuthority>,
    lifecycle: Arc<Mutex<Lifecycle>>,
}

impl NativeShortcutRoleAdapter {
    pub fn on_home_role_changed(&self, user_id: u32) -> Result<(), String> {
        require_attached(
            &self.lifecycle,
            |state| state.role_listener_attached,
            "HOME role listener",
        )?;
        self.shortcut
            .runtime()
            .map_err(error_string)?
            .post_role_changed(user_id)
            .map_err(error_string)
    }
}

/// D03 broadcast delivery edge for the two Shortcut-owned system broadcasts.
#[derive(Clone)]
pub struct NativeShortcutBroadcastAdapter {
    shortcut: Arc<ShortcutAuthority>,
    lifecycle: Arc<Mutex<Lifecycle>>,
}

impl NativeShortcutBroadcastAdapter {
    /// Like API-34's receiver, locale changes before boot completion are ignored.
    pub fn on_locale_changed(&self) -> Result<(), String> {
        {
            let state = lock_lifecycle(&self.lifecycle)?;
            require_active_attached(
                &state,
                state.broadcast_receiver_attached,
                "Shortcut broadcasts",
            )?;
            if !state.boot_completed {
                return Ok(());
            }
        }
        self.shortcut
            .runtime()
            .map_err(error_string)?
            .post_locale_changed()
            .map_err(error_string)
    }
}

/// Complete unpublished Shortcut owner retained by SystemServer.
#[must_use = "SystemServer must publish the Shortcut binder, mark publication, and drive shutdown"]
pub struct NativeShortcutOwner {
    shortcut: Arc<ShortcutAuthority>,
    lifecycle: Arc<Mutex<Lifecycle>>,
}

/// Unpublished owner set and every narrow cross-owner callback edge.
pub struct NativeShortcutSystemServerComposition {
    pub owner: NativeShortcutOwner,
    pub binders: NativeShortcutUnpublishedBinders,
    pub package: NativeShortcutPackageAdapter,
    pub user: NativeShortcutUserAdapter,
    pub activity_manager: NativeShortcutActivityManagerAdapter,
    pub role: NativeShortcutRoleAdapter,
    pub broadcasts: NativeShortcutBroadcastAdapter,
}

impl NativeShortcutOwner {
    pub fn compose_for_system_server(
        dependencies: NativeShortcutSystemServerDependencies,
    ) -> Result<NativeShortcutSystemServerComposition, ShortcutError> {
        let NativeShortcutSystemServerDependencies {
            data_root,
            shortcut_environment,
            shortcut_boot,
            app_search,
            bitmap_codec,
            file_integrity,
            background_thread,
        } = dependencies;
        if !data_root.is_absolute() {
            return Err(ShortcutError::Dependency(
                "Shortcut production composition requires an absolute Android data root".to_owned(),
            ));
        }
        let shortcut = ShortcutAuthority::new(
            data_root,
            crate::native_shortcut_state::ShortcutAuthorityDependencies {
                environment: shortcut_environment,
                boot: shortcut_boot,
                search: app_search,
                bitmap_codec,
                file_integrity,
                // FgThread.getExecutor belongs to each original ShortcutUser constructor,
                // not to ShortcutService's constructor or a Native aggregate prerequisite.
                foreground_executor: None,
            },
        )?;
        // Original constructor order: Context -> LocalServices.addService -> new Handler on
        // BackgroundThread's already-evaluated Looper, before any required manager captures.
        #[cfg(target_os = "android")]
        super::local_service::publish(shortcut.clone())?;
        let handler = background_thread.handler().create_handler(false, false);
        shortcut.attach_background_handler(handler)?;
        let lifecycle = Arc::new(Mutex::new(Lifecycle::default()));
        let gate: Arc<dyn ShortcutBinderReadiness> = Arc::new(ActiveGate {
            lifecycle: lifecycle.clone(),
        });
        let shortcut_service = NativeShortcutService::new(shortcut.clone(), gate.clone());
        let binders = NativeShortcutUnpublishedBinders {
            shortcut: shortcut_service.into_binder(),
        };
        Ok(NativeShortcutSystemServerComposition {
            owner: NativeShortcutOwner {
                shortcut: shortcut.clone(),
                lifecycle: lifecycle.clone(),
            },
            binders,
            package: NativeShortcutPackageAdapter {
                shortcut: shortcut.clone(),
                lifecycle: lifecycle.clone(),
            },
            user: NativeShortcutUserAdapter {
                shortcut: shortcut.clone(),
                lifecycle: lifecycle.clone(),
            },
            activity_manager: NativeShortcutActivityManagerAdapter {
                shortcut: shortcut.clone(),
                lifecycle: lifecycle.clone(),
            },
            role: NativeShortcutRoleAdapter {
                shortcut: shortcut.clone(),
                lifecycle: lifecycle.clone(),
            },
            broadcasts: NativeShortcutBroadcastAdapter {
                shortcut,
                lifecycle,
            },
        })
    }

    /// Returns the existing Shortcut authority for final SystemServer composition only.
    /// Consumers inject an owner-specific process-local adapter; Shortcut does not depend on
    /// those consumers or retain their state.
    pub fn authority(&self) -> Arc<ShortcutAuthority> {
        self.shortcut.clone()
    }

    pub fn mark_package_events_attached(&self) -> Result<(), String> {
        mark_once(
            &self.lifecycle,
            |state| &mut state.package_events_attached,
            "Package events",
        )
    }

    pub fn mark_user_lifecycle_attached(&self) -> Result<(), String> {
        mark_once(
            &self.lifecycle,
            |state| &mut state.user_lifecycle_attached,
            "User lifecycle",
        )
    }

    pub fn mark_role_listener_attached(&self) -> Result<(), String> {
        mark_once(
            &self.lifecycle,
            |state| &mut state.role_listener_attached,
            "HOME role listener",
        )
    }

    pub fn mark_uid_observer_attached(&self) -> Result<(), String> {
        mark_once(
            &self.lifecycle,
            |state| &mut state.uid_observer_attached,
            "AMS UID observer",
        )
    }

    pub fn mark_broadcast_receiver_attached(&self) -> Result<(), String> {
        mark_once(
            &self.lifecycle,
            |state| &mut state.broadcast_receiver_attached,
            "Shortcut broadcasts",
        )
    }

    /// Call immediately after successful registration under `shortcut`.
    pub fn mark_shortcut_published(&self) -> Result<(), String> {
        let mut state = lock_lifecycle(&self.lifecycle)?;
        ensure_active(&state)?;
        if state.shortcut_published {
            return Err("Shortcut Binder publication was marked more than once".to_owned());
        }
        // These old Native aggregate attachment flags are not AOSP publication prerequisites.
        // The real original constructor performs its own registrations before onStart; advanced
        // optional adapters cannot create an extra readiness condition for publication.
        state.shortcut_published = true;
        Ok(())
    }

    pub fn on_lock_settings_ready(&self) -> Result<(), ShortcutError> {
        {
            let mut state = lock_lifecycle(&self.lifecycle).map_err(ShortcutError::Dependency)?;
            ensure_published(&state).map_err(ShortcutError::Dependency)?;
            if state.lock_settings_ready {
                return Err(ShortcutError::Dependency("Shortcut lock-settings-ready was delivered more than once".to_owned()));
            }
            state.lock_settings_ready = true;
        }
        self.shortcut.on_lock_settings_ready()
    }

    pub fn on_boot_completed(&self) -> Result<(), String> {
        {
            let mut state = lock_lifecycle(&self.lifecycle)?;
            ensure_published(&state)?;
            if !state.lock_settings_ready {
                return Err("Shortcut boot-completed arrived before lock-settings-ready".to_owned());
            }
            if state.boot_completed {
                return Err("Shortcut boot-completed was delivered more than once".to_owned());
            }
            state.boot_completed = true;
        }
        self.shortcut.on_boot_completed();
        Ok(())
    }

    /// Mirrors the high-priority shutdown receiver: gate Binder work first, drain pending
    /// bitmap/state writes, and leave shared process threads running.
    pub fn shutdown(&self) -> Result<(), String> {
        {
            let mut state = lock_lifecycle(&self.lifecycle)?;
            if state.shutting_down || state.shutdown {
                return Err("Shortcut shutdown was requested more than once".to_owned());
            }
            state.shutting_down = true;
        }
        let result = self.shortcut.shutdown().map_err(error_string);
        let mut state = lock_lifecycle(&self.lifecycle)?;
        // AOSP commits to shutdown after the high-priority broadcast even when an individual
        // persistence write fails; diagnostics surface the failure, but Binder work must never
        // reopen against a partially torn-down owner.
        state.shutdown = true;
        result
    }
}

fn mark_once(
    lifecycle: &Arc<Mutex<Lifecycle>>,
    select: impl FnOnce(&mut Lifecycle) -> &mut bool,
    name: &str,
) -> Result<(), String> {
    let mut state = lock_lifecycle(lifecycle)?;
    ensure_active(&state)?;
    if state.shortcut_published {
        return Err(format!("{name} was attached after Binder publication"));
    }
    let attached = select(&mut state);
    if *attached {
        return Err(format!("{name} was attached more than once"));
    }
    *attached = true;
    Ok(())
}

fn require_attached(
    lifecycle: &Arc<Mutex<Lifecycle>>,
    attached: impl FnOnce(&Lifecycle) -> bool,
    name: &str,
) -> Result<(), String> {
    let state = lock_lifecycle(lifecycle)?;
    require_active_attached(&state, attached(&state), name)
}

fn require_active_attached(state: &Lifecycle, attached: bool, name: &str) -> Result<(), String> {
    ensure_active(state)?;
    if !attached {
        return Err(format!("{name} callback used before attachment"));
    }
    Ok(())
}

fn ensure_active(state: &Lifecycle) -> Result<(), String> {
    if state.shutting_down || state.shutdown {
        Err("Shortcut owner is shutting down".to_owned())
    } else {
        Ok(())
    }
}

fn ensure_published(state: &Lifecycle) -> Result<(), String> {
    ensure_active(state)?;
    if !state.shortcut_published {
        return Err("Shortcut lifecycle advanced before its Binder was published".to_owned());
    }
    Ok(())
}

fn error_string(error: ShortcutError) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binder_gate_does_not_wait_for_host_publication_bookkeeping() {
        let lifecycle = Arc::new(Mutex::new(Lifecycle::default()));
        let gate = ActiveGate {
            lifecycle: lifecycle.clone(),
        };

        // `addService("shortcut", ...)` makes the Binder externally reachable.  The host's
        // following mark is lifecycle bookkeeping, not a second callability phase.
        assert!(gate.require_shortcut_active().is_ok());

        lock_lifecycle(&lifecycle).unwrap().shutting_down = true;
        assert!(gate.require_shortcut_active().is_err());
    }
}
