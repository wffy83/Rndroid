// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IUiModeManager's original projection authority and RemoteCallbackList lifetimes.

use crate::ui_mode::{lock, original_failure, UiModeManagerService};
use binder::{DeathRecipient, ExceptionCode, IBinder, Interface, SpIBinder, Status, Strong};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_ui_mode_manager_interface::{ContrastCallback, ProjectionCallback,
    UiModeManagerBinder, contrast_callback_from_binder, projection_callback_from_binder};
use native_framework::native_handler_runtime::CallbackFailure;
use std::{collections::BTreeMap, sync::Arc};

const READ_PROJECTION_STATE: &str = "android.permission.READ_PROJECTION_STATE";
const TOGGLE_AUTOMOTIVE_PROJECTION: &str = "android.permission.TOGGLE_AUTOMOTIVE_PROJECTION";
const PROJECTION_TYPE_AUTOMOTIVE: i32 = 1;
const UI_MODE_TYPE_MASK: i32 = 0x0f;

#[derive(Default)]
pub(super) struct ProjectionState {
    // SparseArray keys are signed-int sorted; holders retain insertion order per type.
    holders: BTreeMap<i32, Vec<ProjectionHolder>>,
    listeners: BTreeMap<i32, Vec<ProjectionListener>>,
    contrast_callbacks: BTreeMap<i32, Vec<ContrastListener>>,
}

struct ProjectionHolder {
    package: String,
    token: SpIBinder,
    death: Option<DeathRecipient>,
}
struct ProjectionListener {
    binder: SpIBinder,
    callback: Strong<dyn ProjectionCallback>,
    death: Option<DeathRecipient>,
}
struct ContrastListener {
    binder: SpIBinder,
    _callback: Strong<dyn ContrastCallback>,
    _death: Option<DeathRecipient>,
}

fn status_from_error(error: Box<dyn std::error::Error + Send + Sync>) -> Status {
    native_framework::native_binder_death::failure::callback_failure_to_status(original_failure(error))
}

fn unlink(mut binder: SpIBinder, mut death: Option<DeathRecipient>) {
    if let Some(mut recipient) = death.take() {
        let _ = binder.unlink_to_death(&mut recipient);
    }
}

fn remote_callback_result(result: binder::Result<()>, detail: &str) -> binder::Result<()> {
    if let Err(error) = result {
        if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "UiModeManager",
                &format!("{detail}: {error}"));
            return Ok(());
        }
        return Err(error);
    }
    Ok(())
}

fn packages_for(state: &ProjectionState, projection_type: i32) -> (i32, Vec<String>) {
    let mut active = 0;
    let mut packages = Vec::new();
    for (&kind, holders) in &state.holders {
        if (projection_type & kind) != 0 && !holders.is_empty() {
            active |= kind;
            packages.extend(holders.iter().map(|holder| holder.package.clone()));
        }
    }
    (active, packages)
}

impl UiModeManagerService {
    /// Delivers the original Settings contrast observer through the retained callback list.
    pub(in crate::ui_mode) fn on_contrast_setting_changed(&self)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let user = lock(&self.state).current_user;
        let contrast = self.settings.contrast_level_for_user(user)
            .map_err(native_framework::native_content_runtime::ContentError::into_callback_failure)?;
        let callbacks = {
            let mut state = lock(&self.state);
            let previous = state.contrasts.get(&user).copied().unwrap_or(f32::MAX);
            let changed = (previous - contrast).abs() >= 1e-10;
            if !changed { return Ok(()); }
            state.contrasts.insert(user, contrast);
            state.projection.contrast_callbacks.get(&user).map_or_else(Vec::new,
                |records| records.iter().map(|record| record._callback.clone()).collect::<Vec<_>>())
        };
        for callback in callbacks {
            if let Err(error) = callback.notify_contrast_changed(contrast) {
                if !native_framework::native_binder_death::is_remote_aidl_exception_status(&error) {
                    return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error));
                }
            }
        }
        Ok(())
    }

    fn assert_legit(&self, package: &str) -> binder::Result<()> {
        let uid = BinderTransactionContext::capture().calling_uid() as i32;
        let user = (uid as u32 / 100_000) as i32;
        let package_uid = {
            let _identity = BinderCallingIdentity::clear();
            let manager = self.context.package_manager()?.ok_or_else(||
                Status::new_exception_str(ExceptionCode::NULL_POINTER,
                    Some("UiModeManagerService PackageManager is null")))?;
            manager.package_uid_for_user(Some(package), user)?
        };
        if package_uid == Some(uid) { Ok(()) } else {
            Err(Status::new_exception_str(ExceptionCode::SECURITY,
                Some(&format!("Caller claimed bogus packageName: {package}."))))
        }
    }

    fn assert_single_projection_type(kind: i32) -> binder::Result<()> {
        if kind == 0 || (kind & kind.wrapping_sub(1)) != 0 {
            return Err(Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
                Some("Must specify exactly one projection type.")));
        }
        Ok(())
    }

    fn enforce_projection_type_permission(&self, kind: i32) -> binder::Result<()> {
        if kind & PROJECTION_TYPE_AUTOMOTIVE != 0 {
            self.context.enforce_calling_permission(TOGGLE_AUTOMOTIVE_PROJECTION,
                Some("toggleProjection"))?;
        }
        Ok(())
    }

    fn notify_projection_changed_locked(&self, changed_type: i32) -> binder::Result<()> {
        let keys: Vec<i32> = lock(&self.state).projection.listeners.keys().copied().collect();
        for kind in keys {
            if (changed_type & kind) == 0 { continue; }
            let (active, packages, callbacks) = {
                let state = lock(&self.state);
                let (active, packages) = packages_for(&state.projection, kind);
                let callbacks = state.projection.listeners.get(&kind).map_or_else(Vec::new,
                    |listeners| listeners.iter().map(|listener| listener.callback.clone()).collect());
                (active, packages, callbacks)
            };
            for callback in callbacks {
                remote_callback_result(callback.on_projection_state_changed(active,
                    packages.clone()), "Failed a call to onProjectionStateChanged()")?;
            }
        }
        Ok(())
    }

    fn release_projection_unchecked(&self, kind: i32, package: &str) -> binder::Result<bool> {
        let _monitor = self.monitor.enter();
        let removed = {
            let mut state = lock(&self.state);
            let mut removed = Vec::new();
            if let Some(holders) = state.projection.holders.get_mut(&kind) {
                for index in (0..holders.len()).rev() {
                    if holders[index].package == package {
                        removed.push(holders.remove(index));
                    }
                }
            }
            removed
        };
        if removed.is_empty() {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "UiModeManager",
                &format!("{package} tried to release projection type {kind} but was not set by that package."));
            return Ok(false);
        }
        for holder in removed { unlink(holder.token, holder.death); }
        self.notify_projection_changed_locked(kind)?;
        Ok(true)
    }

    fn add_projection_listener(self: &Arc<Self>, listener: SpIBinder, kind: i32)
        -> binder::Result<()> {
        self.context.enforce_calling_or_self_permission(READ_PROJECTION_STATE,
            Some("addOnProjectionStateChangedListener"))?;
        if kind == 0 { return Ok(()); }
        let callback = projection_callback_from_binder(listener.clone())?;
        let _monitor = self.monitor.enter();
        {
            let mut state = lock(&self.state);
            let listeners = state.projection.listeners.entry(kind).or_default();
            if listeners.iter().any(|record| record.binder == listener) { return Ok(()); }
        }
        let mut linked = listener.clone();
        let death = if linked.is_remote() {
            let owner = Arc::downgrade(self);
            let dead_binder = listener.clone();
            let mut recipient = DeathRecipient::new(move || {
                if let Some(owner) = owner.upgrade() {
                    owner.remove_dead_projection_listener(&dead_binder);
                }
            });
            // RemoteCallbackList.register returns false, not a fabricated successful entry,
            // when linkToDeath finds a dead remote process.
            if linked.link_to_death(&mut recipient).is_err() { return Ok(()); }
            Some(recipient)
        } else { None };
        {
            let mut state = lock(&self.state);
            state.projection.listeners.entry(kind).or_default().push(ProjectionListener {
                binder: listener, callback: callback.clone(), death,
            });
        }
        if linked.is_remote() && linked.ping_binder().is_err() {
            self.remove_dead_projection_listener(&linked);
            return Ok(());
        }
        let (active, packages) = packages_for(&lock(&self.state).projection, kind);
        if !packages.is_empty() {
            remote_callback_result(callback.on_projection_state_changed(active, packages),
                "Failed a call to onProjectionStateChanged() during listener registration")?;
        }
        Ok(())
    }

    fn remove_dead_projection_listener(&self, binder: &SpIBinder) {
        let _monitor = self.monitor.enter();
        let removed = {
            let mut state = lock(&self.state);
            let mut removed = Vec::new();
            for records in state.projection.listeners.values_mut() {
                for index in (0..records.len()).rev() {
                    if records[index].binder == *binder { removed.push(records.remove(index)); }
                }
            }
            removed
        };
        // A final Binder/recipient release may reenter. Keep mLock, never the extra Rust lock.
        drop(removed);
    }

    fn remove_projection_listener(&self, listener: SpIBinder) -> binder::Result<()> {
        self.context.enforce_calling_or_self_permission(READ_PROJECTION_STATE,
            Some("removeOnProjectionStateChangedListener"))?;
        let _monitor = self.monitor.enter();
        let mut removed = Vec::new();
        {
            let mut state = lock(&self.state);
            for records in state.projection.listeners.values_mut() {
                for index in (0..records.len()).rev() {
                    if records[index].binder == listener { removed.push(records.remove(index)); }
                }
            }
        }
        for record in removed { unlink(record.binder, record.death); }
        Ok(())
    }

    fn request_projection(self: &Arc<Self>, token: SpIBinder, kind: i32,
        package: String) -> binder::Result<bool> {
        self.assert_legit(&package)?;
        Self::assert_single_projection_type(kind)?;
        self.enforce_projection_type_permission(kind)?;
        let _monitor = self.monitor.enter();
        {
            let mut state = lock(&self.state);
            let holders = state.projection.holders.entry(kind).or_default();
            if holders.iter().any(|holder| holder.package == package) { return Ok(true); }
            if kind == PROJECTION_TYPE_AUTOMOTIVE && !holders.is_empty() { return Ok(false); }
        }
        let mut linked = token.clone();
        let death = {
            let owner = Arc::downgrade(self);
            let dead_package = package.clone();
            let mut recipient = DeathRecipient::new(move || {
                if let Some(owner) = owner.upgrade() {
                    let _ = owner.release_projection_unchecked(kind, &dead_package);
                }
            });
            if linked.is_remote() {
                if let Err(error) = linked.link_to_death(&mut recipient) {
                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "UiModeManager",
                        &format!("linkToDeath failed for projection requester: {package}: {error}"));
                    return Ok(false);
                }
                Some(recipient)
            } else { None }
        };
        lock(&self.state).projection.holders.entry(kind).or_default().push(ProjectionHolder {
            package, token, death,
        });
        if linked.is_remote() && linked.ping_binder().is_err() {
            let dead_package = lock(&self.state).projection.holders.get(&kind)
                .and_then(|holders| holders.last()).map(|holder| holder.package.clone());
            if let Some(dead_package) = dead_package {
                let _ = self.release_projection_unchecked(kind, &dead_package)?;
            }
            return Ok(false);
        }
        self.notify_projection_changed_locked(kind)?;
        Ok(true)
    }

    fn add_contrast_callback(self: &Arc<Self>, binder: SpIBinder) -> binder::Result<()> {
        let user = Self::calling_user();
        let callback = contrast_callback_from_binder(binder.clone())?;
        let _monitor = self.monitor.enter();
        {
            let mut state = lock(&self.state);
            if state.projection.contrast_callbacks.entry(user).or_default().iter()
                .any(|record| record.binder == binder) { return Ok(()); }
        }
        let mut linked = binder.clone();
        let death = if linked.is_remote() {
            let owner = Arc::downgrade(self);
            let dead = binder.clone();
            let mut recipient = DeathRecipient::new(move || {
                if let Some(owner) = owner.upgrade() { owner.remove_dead_contrast_callback(user, &dead); }
            });
            if linked.link_to_death(&mut recipient).is_err() { return Ok(()); }
            Some(recipient)
        } else { None };
        lock(&self.state).projection.contrast_callbacks.entry(user).or_default().push(
            ContrastListener { binder, _callback: callback, _death: death });
        if linked.is_remote() && linked.ping_binder().is_err() {
            self.remove_dead_contrast_callback(user, &linked);
        }
        Ok(())
    }

    fn remove_dead_contrast_callback(&self, user: i32, binder: &SpIBinder) {
        let _monitor = self.monitor.enter();
        let removed = {
            let mut state = lock(&self.state);
            let mut removed = Vec::new();
            if let Some(records) = state.projection.contrast_callbacks.get_mut(&user) {
                for index in (0..records.len()).rev() {
                    if records[index].binder == *binder { removed.push(records.remove(index)); }
                }
            }
            removed
        };
        drop(removed);
    }
}

pub(in crate::ui_mode) struct UiModeBinder(pub(in crate::ui_mode) Arc<UiModeManagerService>);
impl Interface for UiModeBinder {}
impl UiModeManagerBinder for UiModeBinder {
    fn add_callback(&self, callback: SpIBinder) -> binder::Result<()> {
        self.0.add_contrast_callback(callback)
    }
    fn get_current_mode_type(&self) -> binder::Result<i32> {
        let _identity = BinderCallingIdentity::clear();
        let _monitor = self.0.monitor.enter();
        Ok(lock(&self.0.state).current_ui_mode & UI_MODE_TYPE_MASK)
    }
    fn get_contrast(&self) -> binder::Result<f32> {
        let _monitor = self.0.monitor.enter();
        self.0.contrast_locked().map_err(status_from_error)
    }
    fn add_projection_listener(&self, listener: SpIBinder, projection_type: i32)
        -> binder::Result<()> { self.0.add_projection_listener(listener, projection_type) }
    fn remove_projection_listener(&self, listener: SpIBinder) -> binder::Result<()> {
        self.0.remove_projection_listener(listener)
    }
    fn request_projection(&self, token: SpIBinder, projection_type: i32,
        calling_package: String) -> binder::Result<bool> {
        self.0.request_projection(token, projection_type, calling_package)
    }
    fn release_projection(&self, projection_type: i32, calling_package: String)
        -> binder::Result<bool> {
        self.0.assert_legit(&calling_package)?;
        UiModeManagerService::assert_single_projection_type(projection_type)?;
        self.0.enforce_projection_type_permission(projection_type)?;
        self.0.release_projection_unchecked(projection_type, &calling_package)
    }
    fn get_active_projection_types(&self) -> binder::Result<i32> {
        self.0.context.enforce_calling_or_self_permission(READ_PROJECTION_STATE,
            Some("getActiveProjectionTypes"))?;
        let _monitor = self.0.monitor.enter();
        let state = lock(&self.0.state);
        Ok(state.projection.holders.iter().fold(0,
            |types, (&kind, holders)| if holders.is_empty() { types } else { types | kind }))
    }
}
