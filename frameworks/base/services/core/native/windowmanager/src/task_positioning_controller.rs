// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! TaskPositioningController's original constructor state. The task-drag entry points need
//! DisplayContent, InputWindowHandle and WindowState; this class is not yet operational.

use crate::window_manager::wms_instance::WindowManagerService;
use native_framework::native_surface_control_client::Transaction;
use std::sync::{Arc, Mutex, Weak};

struct InputSurface;
struct PositioningDisplay;
struct TaskPositioner;

/// One WMS-owned task-positioning controller, with its own Transaction and temporary Rect.
#[allow(dead_code)]
pub(in crate::window_manager) struct TaskPositioningController {
    service: Weak<WindowManagerService>,
    input_surface: Mutex<Option<InputSurface>>,
    positioning_display: Mutex<Option<PositioningDisplay>>,
    task_positioner: Mutex<Option<TaskPositioner>>,
    tmp_clip_rect: Mutex<[i32; 4]>,
    transaction: Mutex<Transaction>,
}

impl TaskPositioningController {
    /// `new Rect()` precedes the constructor body; the body's transaction factory call is
    /// independent of WindowAnimator, WindowSurfacePlacer and SurfaceAnimationRunner's copies.
    pub(in crate::window_manager) fn new(service: &Arc<WindowManagerService>) -> Arc<Self> {
        Arc::new(Self {
            service: Arc::downgrade(service),
            input_surface: Mutex::new(None),
            positioning_display: Mutex::new(None),
            task_positioner: Mutex::new(None),
            tmp_clip_rect: Mutex::new([0; 4]),
            transaction: Mutex::new(Transaction::new()),
        })
    }
}

impl TaskPositioningController{
    pub(in crate::window_manager) fn handle_tap_outside_task(self:&Arc<Self>,display:Arc<crate::window_manager::display_content::DisplayContent>,x:i32,y:i32)
        ->Result<(),native_framework::native_handler_runtime::CallbackFailure>{
        self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .post_tap_outside_task(self.clone(),display,x,y)
    }
    pub(in crate::window_manager) fn handle_deferred_tap(&self,display:&Arc<crate::window_manager::display_content::DisplayContent>,x:i32,y:i32)
        ->Result<(),native_framework::native_handler_runtime::CallbackFailure>{
        let service=self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.global_lock_for_animator()?.with_lock(||{
            let Some(task)=display.find_task_for_resize_point(x,y)? else{return Ok(());};
            if !task.is_resizeable_for_info()?{return Ok(());}
            // A real resizable drag is outside the selected fullscreen Home path;
            // do not return a successful Future or a fabricated positioning session.
            Err(crate::window_manager::display_area::ordering_failure("TaskPositioning positive resize/startPositioningLocked Future is not paired"))
        })
    }
}
