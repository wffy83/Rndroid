// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/VrController.java
// Copyright (C) 2017 The Android Open Source Project

//! VrController's constructor, LocalServices registration and persistent-mode callback.

use crate::native_activity_task_manager::system_ready::{
    ActivityTaskManagerVrPersistentModeListener, ActivityTaskManagerVrService,
    ActivityTaskManagerVrServiceSource,
};
use crate::native_activity_task_manager::ActivityTaskGlobal;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

const FLAG_VR_MODE: i32 = 1;
const FLAG_PERSISTENT_VR_MODE: i32 = 2;

struct VrState {
    global_lock: Arc<ActivityTaskGlobal>,
    flags: AtomicI32,
    render_thread_tid: AtomicI32,
}

struct PersistentModeListener(Arc<VrState>);

impl ActivityTaskManagerVrPersistentModeListener for PersistentModeListener {
    fn on_persistent_vr_state_changed(&self, enabled: bool) -> Result<(), String> {
        // The Binder callback locks the same ATMS/AMS global monitor. Scheduling is only
        // needed if a later VR operation has installed a nonzero render TID.
        let _monitor = self.0.global_lock.monitor.enter();
        let flags = self.0.flags.load(Ordering::SeqCst);
        let tid = self.0.render_thread_tid.load(Ordering::Relaxed);
        if enabled {
            if flags & FLAG_VR_MODE != 0 && flags & FLAG_PERSISTENT_VR_MODE == 0 && tid > 0 {
                return Err("VrController render-thread scheduler is not connected".to_owned());
            }
            self.0
                .flags
                .store(flags | FLAG_PERSISTENT_VR_MODE, Ordering::SeqCst);
        } else {
            if flags & FLAG_PERSISTENT_VR_MODE != 0 && tid > 0 {
                return Err(
                    "VrController persistent render-thread scheduler is not connected".to_owned(),
                );
            }
            self.0
                .flags
                .store(flags & !FLAG_PERSISTENT_VR_MODE, Ordering::SeqCst);
        }
        Ok(())
    }
}

/// One VrController created by ATMS.initialize after RecentTasks.setRecentTasks.
#[allow(dead_code)]
pub(in crate::native_activity_task_manager) struct VrController {
    state: Arc<VrState>,
    listener: Arc<dyn ActivityTaskManagerVrPersistentModeListener>,
    service: Mutex<Option<Arc<dyn ActivityTaskManagerVrService>>>,
}

impl VrController {
    /// Original volatile mVrState gate, evaluated before WPC posts to ATMS.mH.
    pub(in crate::native_activity_task_manager) fn is_interesting_to_sched_group(&self) -> bool {
        self.state.flags.load(Ordering::SeqCst) & (FLAG_VR_MODE | FLAG_PERSISTENT_VR_MODE) != 0
    }

    /// Original onTopProcChangedLocked/setVrRenderThreadLocked for the reached
    /// zero render-TID state. Nonzero producers remain in the unpaired VR path.
    pub(in crate::native_activity_task_manager) fn on_top_proc_changed_locked(&self, process: &crate::native_activity_task_manager::ActivityTaskWindowProcessController)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let current = self.state.render_thread_tid.load(Ordering::SeqCst);
        let group = process.current_scheduling_group_for_oom();
        let tid = process.vr_thread_tid_for_oom();
        if group == 3 {
            let flags = self.state.flags.load(Ordering::SeqCst);
            if flags & FLAG_VR_MODE == 0 || flags & FLAG_PERSISTENT_VR_MODE != 0 {
                return Ok(()); // Original suppressLogs=true returns existing VR TID.
            }
            if current == tid { return Ok(()); }
        } else if tid != current { return Ok(()); }
        if current == 0 && tid == 0 { return Ok(()); }
        Err(native_framework::native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "original nonzero VR render-thread scheduling producer is not paired")))
    }

    pub(in crate::native_activity_task_manager) fn construct(global_lock: Arc<ActivityTaskGlobal>) -> Arc<Self> {
        let state = Arc::new(VrState {
            global_lock,
            flags: AtomicI32::new(0),
            render_thread_tid: AtomicI32::new(0),
        });
        Arc::new(Self {
            listener: Arc::new(PersistentModeListener(Arc::clone(&state))),
            state,
            service: Mutex::new(None),
        })
    }

    /// AOSP VrController.onSystemReady always queries LocalServices, regardless of features.
    /// The mVrService field is assigned before listener registration; a registration failure
    /// does not roll that assignment back.
    pub(in crate::native_activity_task_manager) fn on_system_ready(
        &self,
        source: &dyn ActivityTaskManagerVrServiceSource,
    ) -> Result<(), String> {
        if let Some(service) = source.current_service()? {
            *self
                .service
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(Arc::clone(&service));
            service.add_persistent_mode_state_listener(Arc::clone(&self.listener))?;
        }
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn service_present(&self) -> bool {
        self.service
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_some()
    }

    pub(in crate::native_activity_task_manager) fn persistent_mode_enabled(&self) -> bool {
        self.state.flags.load(Ordering::SeqCst) & FLAG_PERSISTENT_VR_MODE != 0
    }
}
