// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ATMS's partial, independently synchronized mirror of AMS ActiveUids.
//!
//! `ActiveUids.put/remove` call the local ATMS service while AMS and mProcLock are held.
//! Java synchronizes only on this mirror for those callbacks, not on ATMS mGlobalLock.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::{collections::BTreeMap, sync::Mutex};
use native_monitor_client::Monitor;

use crate::native_activity_task_manager::ActivityTaskManagerAuthority;

/// The UID process states owned by ActivityTaskManagerService.mActiveUids.
pub(in crate::native_activity_task_manager) struct MirrorActiveUids {
    monitor: Monitor,
    // Both original SparseIntArray fields use this object's one synchronized monitor.
    fields: Mutex<MirrorFields>,
}

#[derive(Default)]
struct MirrorFields {
    uid_states: BTreeMap<i32, i32>,
    num_non_app_visible_windows: BTreeMap<i32, i32>,
}

impl Default for MirrorActiveUids {
    fn default() -> Self { Self { monitor: Monitor::new(), fields: Mutex::new(MirrorFields::default()) } }
}

impl MirrorActiveUids {
    /// Original synchronized MirrorActiveUids.onNonAppSurfaceVisibilityChanged.
    /// This is the same mirror, not WMS's window count or a process-state copy.
    fn on_non_app_surface_visibility_changed(&self, uid: i32, visible: bool) {
        let _monitor = self.monitor.enter();
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let counts = &mut fields.num_non_app_visible_windows;
        if let Some(previous) = counts.get(&uid).copied() {
            let count = previous.wrapping_add(if visible { 1 } else { -1 });
            if count > 0 { counts.insert(uid, count); } else { counts.remove(&uid); }
        } else if visible {
            counts.insert(uid, 1);
        }
    }
    /// Original `MirrorActiveUids.onUidActive`: insert or replace the supplied process state.
    pub(in crate::native_activity_task_manager) fn on_uid_active(&self, uid: i32, proc_state: i32) {
        let _monitor = self.monitor.enter();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .uid_states.insert(uid, proc_state);
    }

    /// Original `MirrorActiveUids.onUidInactive`: deleting an absent UID is also harmless.
    pub(in crate::native_activity_task_manager) fn on_uid_inactive(&self, uid: i32) {
        let _monitor = self.monitor.enter();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .uid_states.remove(&uid);
    }

    fn on_uid_proc_state_changed(&self, uid: i32, proc_state: i32) {
        let _monitor = self.monitor.enter();
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(state) = fields.uid_states.get_mut(&uid) {
            *state = proc_state;
        }
    }
    /// Original synchronized getUidState: the same SparseIntArray/default value.
    #[allow(dead_code)]
    pub(in crate::native_activity_task_manager) fn get_uid_state(&self, uid: i32) -> i32 {
        let _monitor = self.monitor.enter();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .uid_states.get(&uid).copied().unwrap_or(20)
    }

    /// Original synchronized hasNonAppVisibleWindow, on this same monitor.
    #[allow(dead_code)]
    pub(in crate::native_activity_task_manager) fn has_non_app_visible_window(&self, uid: i32) -> bool {
        let _monitor = self.monitor.enter();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .num_non_app_visible_windows.get(&uid).copied().unwrap_or(0) > 0
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn dump_anr(&self,
        writer: &native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix: &[u16]) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // Java holds this one reentrant object monitor for the entire dump. Rust
        // storage loans end before the writer/CF/source code is entered.
        let _monitor = self.monitor.enter();
        let mut heading = prefix.to_vec();
        heading.extend("NumNonAppVisibleWindowUidMap:[".encode_utf16());
        super::anr_diagnostics::print(writer, &heading)?;
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .num_non_app_visible_windows.len();
        for index in (0..count).rev() {
            let (uid, count) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.num_non_app_visible_windows.iter().nth(index)
                    .map(|(uid, count)| (*uid, *count))
                    .expect("same synchronized MirrorActiveUids SparseIntArray index")
            };
            super::anr_diagnostics::print(writer,
                &format!(" {uid}:{count}").to_utf16_vec())?;
        }
        super::anr_diagnostics::line(writer, &[u16::from(b']')])
    }

}

impl ActivityTaskManagerAuthority {
    /// LocalService updates only an already-active entry under the mirror's monitor.
    pub fn on_uid_proc_state_changed(&self, uid: i32, proc_state: i32) {
        self.active_uids.on_uid_proc_state_changed(uid, proc_state);
    }
    /// WindowState's original non-application Surface callback enters only the
    /// mActiveUids mirror monitor; no global task lock or identity hop is added.
    pub fn on_non_app_surface_visibility_changed(&self, uid: i32, visible: bool) {
        self.active_uids.on_non_app_surface_visibility_changed(uid, visible);
    }
    /// Original LocalService.onUidActive. AMS calls this under its process lock, while ATMS
    /// enters only the mirror's own monitor, not its global task monitor.
    pub(in crate::native_activity_task_manager) fn on_uid_active(&self, uid: i32, proc_state: i32) {
        self.active_uids.on_uid_active(uid, proc_state);
    }

    /// Original LocalService.onUidInactive, including an already-absent UID.
    pub(in crate::native_activity_task_manager) fn on_uid_inactive(&self, uid: i32) {
        self.active_uids.on_uid_inactive(uid);
    }
}
