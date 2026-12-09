// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Android 14 WindowManagerThreadPriorityBooster's original transition/lock behavior.
use crate::native_animation_thread::AnimationThread;
use native_framework::native_handler_runtime::{THREAD_PRIORITY_DISPLAY, THREAD_PRIORITY_TOP_APP_BOOST};
use native_monitor_client::Monitor;
use native_framework::native_process_priority::{my_tid, set_thread_priority, PriorityError};
use crate::native_surface_animation_thread::SurfaceAnimationThread;
use crate::thread_priority_booster::ThreadPriorityBooster;
use std::{cell::UnsafeCell, io, sync::Arc};

const INDEX_WINDOW: i32 = 5; // LockGuard.INDEX_WINDOW; its guard is disabled in this build.

#[derive(Default)]
struct Flags {
    app_transition_running: bool,
    bounds_animation_running: bool,
}

/// One WMS static instance. `mLock` is distinct from the ATMS global lock.
pub(in crate::window_manager) struct WindowManagerThreadPriorityBooster {
    base: Arc<ThreadPriorityBooster>,
    lock: Monitor,
    flags: UnsafeCell<Flags>,
    animation_thread_id: i32,
    surface_animation_thread_id: i32,
}
// Every Flags access occurs under the original recursive mLock monitor.
unsafe impl Send for WindowManagerThreadPriorityBooster {}
unsafe impl Sync for WindowManagerThreadPriorityBooster {}

impl WindowManagerThreadPriorityBooster {
    /// Original superclass construction followed by the two process-shared thread lookups.
    pub(in crate::window_manager) fn new() -> io::Result<Self> {
        let base = ThreadPriorityBooster::new(THREAD_PRIORITY_DISPLAY, INDEX_WINDOW);
        let lock = Monitor::new();
        let animation_thread_id = AnimationThread::process_shared()?.thread_id();
        let surface_animation_thread_id = SurfaceAnimationThread::process_shared()?.thread_id();
        Ok(Self { base, lock, flags: UnsafeCell::new(Flags::default()),
            animation_thread_id, surface_animation_thread_id })
    }

    /// Original override excludes both animation threads from lock-scoped boost/reset.
    pub(in crate::window_manager) fn boost(&self) -> Result<(), PriorityError> {
        let tid = my_tid();
        if tid == self.animation_thread_id || tid == self.surface_animation_thread_id {
            return Ok(());
        }
        self.base.boost()
    }

    /// Original paired reset, likewise excluding both animation threads.
    pub(in crate::window_manager) fn reset(&self) -> Result<(), PriorityError> {
        let tid = my_tid();
        if tid == self.animation_thread_id || tid == self.surface_animation_thread_id {
            return Ok(());
        }
        self.base.reset()
    }

    /// AppTransition's changed-only priority update under WMS's separate mLock.
    pub(in crate::window_manager) fn set_app_transition_running(&self, running: bool) -> Result<(), PriorityError> {
        let _guard = self.lock.enter();
        let flags = unsafe { &mut *self.flags.get() };
        if flags.app_transition_running != running {
            flags.app_transition_running = running;
            let app = flags.app_transition_running;
            let bounds = flags.bounds_animation_running;
            self.update_priority_locked(app, bounds)?;
        }
        Ok(())
    }

    /// BoundsAnimationController's changed-only update under the same mLock.
    pub(in crate::window_manager) fn set_bounds_animation_running(&self, running: bool) -> Result<(), PriorityError> {
        let _guard = self.lock.enter();
        let flags = unsafe { &mut *self.flags.get() };
        if flags.bounds_animation_running != running {
            flags.bounds_animation_running = running;
            let app = flags.app_transition_running;
            let bounds = flags.bounds_animation_running;
            self.update_priority_locked(app, bounds)?;
        }
        Ok(())
    }

    fn update_priority_locked(&self, app: bool, bounds: bool) -> Result<(), PriorityError> {
        let priority = if app || bounds { THREAD_PRIORITY_TOP_APP_BOOST }
            else { THREAD_PRIORITY_DISPLAY };
        // A failure keeps already-updated flags/target/TID, as the Java method has no rollback.
        self.base.set_boost_to_priority(priority)?;
        set_thread_priority(self.animation_thread_id, priority)?;
        set_thread_priority(self.surface_animation_thread_id, priority)
    }
}
