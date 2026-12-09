// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! EmbeddedWindowController's three original maps and same ATMS/global-lock identity.
//! Input-channel registration, Binder death and host-process tracking are later consumers.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::SpIBinder;
use crate::window_manager::activity_record::ActivityRecord;
use native_framework::native_handler_runtime::CallbackFailure;
use crate::native_activity_task_manager::{ActivityTaskManagerAuthority, WindowManagerGlobalLock};
use std::sync::{Arc, Mutex, Weak};

struct EmbeddedWindow {
    service: Weak<crate::window_manager::wms_instance::WindowManagerService>,
    client: SpIBinder,
    focus_grant_token: SpIBinder,
    input_channel: Mutex<Option<Arc<native_framework::native_framework_input_channel::InputChannel>>>,
    host_window_state: Option<Weak<dyn crate::window_manager::root_window_container::RootWindowState>>,
    host_activity_record: Option<Weak<ActivityRecord>>,
    owner_pid: i32,
    owner_uid: i32,
}

impl EmbeddedWindow {
    fn on_removed(&self) -> Result<(), CallbackFailure> {
        if self.input_channel.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_none() { return Ok(()); }
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let input = service.input_manager_for_display_content().map_err(CallbackFailure::new)?;
        let channel = self.input_channel.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let token = channel.token().ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(
                &"connectionToken must not be null".to_utf16_vec()))
        })?;
        input.remove_input_channel(Some(&token))?;
        // The native removal precedes dispose. A failure above leaves this member
        // and both secondary maps unchanged, with no rollback of the primary map.
        let channel = self.input_channel.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        channel.dispose();
        let previous = self.input_channel.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        drop(previous);
        Ok(())
    }
}

/// One WMS-owned controller. No embedded window is inserted by its constructor.
#[allow(dead_code)]
pub(in crate::window_manager) struct EmbeddedWindowController {
    windows: Mutex<Vec<(SpIBinder, Arc<EmbeddedWindow>)>>,
    windows_by_focus_token: Mutex<Vec<(SpIBinder, Arc<EmbeddedWindow>)>>,
    windows_by_window_token: Mutex<Vec<(SpIBinder, Arc<EmbeddedWindow>)>>,
    global_lock: WindowManagerGlobalLock,
    atm: Weak<ActivityTaskManagerAuthority>,
}

impl EmbeddedWindowController {
    /// Actual original by-input-token map. No host/client token is substituted.
    pub(in crate::window_manager) fn has_input_token(&self, token: Option<&SpIBinder>) -> bool {
        token.map_or(false, |token| self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().any(|(key, _)| key == token))
    }
    /// Same existing by-window-token map. Embedded InputTarget behavior remains explicit
    /// pending support; a present entry must not be silently returned as a missing target.
    pub(in crate::window_manager) fn has_window_token(&self, token: Option<&SpIBinder>) -> bool {
        token.map_or(false, |token| self.windows_by_window_token.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|(key, _)| key == token))
    }

    pub(in crate::window_manager) fn ime_control_target_for_window_token(&self, token: &SpIBinder,
        default_display: &crate::window_manager::display_content::DisplayContent)
        -> Result<Option<Arc<dyn crate::window_manager::insets_state_controller::InsetsControlTarget>>,
            CallbackFailure> {
        let entry = self.windows_by_window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().find(|(key, _)| key == token).map(|(_, entry)| entry.clone());
        let Some(entry) = entry else { return Ok(None); };
        if let Some(host) = entry.host_window_state.as_ref().and_then(Weak::upgrade) {
            let host = host.retained_window_reference();
            return host.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .ime_host_or_fallback(&host.window);
        }
        Ok(default_display.remote_insets_control_target().map(|target| target.as_control_target()))
    }
    /// Original reverse ArrayMap removal. onRemoved precedes both secondary-map removals,
    /// including when its real InputManager/channel removal throws.
    pub(in crate::window_manager) fn remove(&self, client: &SpIBinder) -> Result<(), CallbackFailure> {
        let mut index = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        while index > 0 {
            index -= 1;
            let window = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).map(|(_, window)| window.clone());
            let Some(window) = window else { continue; };
            if &window.client != client { continue; }
            let removed = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(index);
            // Java removeAt(i).onRemoved(): the entry has already been removed on failure.
            window.on_removed()?;
            self.remove_secondary_entries(&window);
            drop(removed);
            return Ok(());
        }
        Ok(())
    }

    pub(in crate::window_manager) fn on_window_removed(&self, host: &dyn crate::window_manager::root_window_container::RootWindowState)
        -> Result<(), CallbackFailure> {
        let mut index = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        while index > 0 {
            index -= 1;
            let window = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).map(|(_, window)| window.clone());
            let Some(window) = window else { continue; };
            let matches = window.host_window_state.as_ref().and_then(Weak::upgrade)
                .as_ref().map_or(false, |window| std::ptr::eq(
                    Arc::as_ptr(window).cast::<()>(),
                    (host as *const dyn crate::window_manager::root_window_container::RootWindowState).cast::<()>()));
            if !matches { continue; }
            let removed = self.windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(index);
            window.on_removed()?;
            self.remove_secondary_entries(&window);
            drop(removed);
        }
        Ok(())
    }

    fn remove_secondary_entries(&self, window: &EmbeddedWindow) {
        let removed_focus = {
            let mut windows = self.windows_by_focus_token.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            windows.iter().position(|(token, _)| token == &window.focus_grant_token)
                .map(|index| windows.remove(index))
        };
        drop(removed_focus);
        let removed_token = {
            let mut windows = self.windows_by_window_token.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            windows.iter().position(|(token, _)| token == &window.client)
                .map(|index| windows.remove(index))
        };
        drop(removed_token);
    }
    pub(in crate::window_manager) fn on_activity_removed(&self, activity: &Arc<ActivityRecord>)
        -> Result<(), CallbackFailure> {
        let windows: Vec<_> = self.windows.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).iter()
            .map(|(_, window)| window.clone()).collect();
        for window in windows.into_iter().rev() {
            if window.host_activity_record.as_ref().and_then(Weak::upgrade)
                .as_ref().map_or(false, |host| Arc::ptr_eq(host, activity)) {
                let atm = self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if let Some(process) = atm.process_controller_for_launch_pid_uid(window.owner_pid, window.owner_uid)? {
                    let record: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord> = activity.clone();
                    process.remove_host_activity(&record);
                }
            }
        }
        Ok(())
    }
    /// Constructs ArrayMaps before assigning ATMS and asking that same ATMS for mGlobalLock.
    pub(in crate::window_manager) fn new(atm: &Arc<ActivityTaskManagerAuthority>) -> Arc<Self> {
        let windows = Mutex::new(Vec::new());
        let windows_by_focus_token = Mutex::new(Vec::new());
        let windows_by_window_token = Mutex::new(Vec::new());
        let service = Arc::downgrade(atm);
        let global_lock = atm.window_manager_global_lock();
        Arc::new(Self {
            windows,
            windows_by_focus_token,
            windows_by_window_token,
            global_lock,
            atm: service,
        })
    }
}
