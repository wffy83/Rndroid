// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WMS's pre-constructor-body MousePositionTracker field object.

use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::MotionEventView;
use native_monitor_client::Monitor;
use native_framework::native_window_manager_policy_constants::PointerEventListener;
use std::sync::Mutex;

const INVALID_DISPLAY: i32 = -1;
const SOURCE_MOUSE: i32 = 0x00002002;

#[derive(Default)]
struct PositionState {
    latest_event_was_mouse: bool,
    latest_mouse_x: f32,
    latest_mouse_y: f32,
    pointer_display_id: i32,
}

/// The same WMS-owned listener object later registered by each DisplayContent.
/// Its monitor represents `synchronized (this)` for updates and reads; the
/// Rust mutex only carries the four fields and is never held across callbacks.
#[allow(dead_code)]
pub(in crate::window_manager) struct MousePositionTracker {
    monitor: Monitor,
    state: Mutex<PositionState>,
}

#[allow(dead_code)]
impl MousePositionTracker {
    /// Java field initialization runs before WMS's first constructor statement.
    pub(in crate::window_manager) fn new() -> Self {
        Self {
            monitor: Monitor::new(),
            state: Mutex::new(PositionState {
                pointer_display_id: INVALID_DISPLAY,
                ..PositionState::default()
            }),
        }
    }

    /// Sets the last event's mouse flag before checking whether its display
    /// matches the pointer's current display, as the original method does.
    pub(in crate::window_manager) fn update_position(&self, display_id: i32, x: f32, y: f32) -> bool {
        let _monitor = self.monitor.enter();
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.latest_event_was_mouse = true;
        if display_id != state.pointer_display_id {
            return false;
        }
        state.latest_mouse_x = x;
        state.latest_mouse_y = y;
        true
    }

    /// Original InputManagerService pointer-display callback mutation.
    pub(in crate::window_manager) fn set_pointer_display_id(&self, display_id: i32) {
        let _monitor = self.monitor.enter();
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pointer_display_id = display_id;
    }

    /// Original non-mouse MotionEvent branch, reached through the future
    /// PointerEventDispatcher rather than called during WMS construction.
    pub(in crate::window_manager) fn mark_non_mouse_event(&self) {
        let _monitor = self.monitor.enter();
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .latest_event_was_mouse = false;
    }

    /// Reads the four fields under the same Java object monitor.
    pub(in crate::window_manager) fn snapshot(&self) -> (bool, f32, f32, i32) {
        let _monitor = self.monitor.enter();
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            state.latest_event_was_mouse,
            state.latest_mouse_x,
            state.latest_mouse_y,
            state.pointer_display_id,
        )
    }
}

impl PointerEventListener for MousePositionTracker {
    fn diagnostic_string(&self)->String{
        format!("com.android.server.wm.WindowManagerService$MousePositionTracker@{:x}",self as *const Self as usize as u32)
    }
    fn on_pointer_event(self: std::sync::Arc<Self>, motion: &std::sync::Arc<native_framework::native_motion_event::MotionEvent>) -> Result<(), CallbackFailure> {
        let event=unsafe{MotionEventView::from_borrowed(motion.borrowed_native_for_dispatch())};
        if (event.source() & SOURCE_MOUSE) == SOURCE_MOUSE {
            let (x, y) = match (event.raw_x(0), event.raw_y(0)) {
                (Some(x), Some(y)) => (x, y),
                _ => {
                    return Err(CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "mouse MotionEvent has no pointer zero",
                    )))
                }
            };
            self.update_position(event.display_id(), x, y);
        } else {
            self.mark_non_mouse_event();
        }
        Ok(())
    }
}
