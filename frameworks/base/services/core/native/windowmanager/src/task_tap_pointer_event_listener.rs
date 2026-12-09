// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! TaskTap's original touch-exclusion and resize cursor listener.

use crate::window_manager::display_content::DisplayContent;
use crate::window_manager::wms_instance::WindowManagerService;
use native_framework::native_graphics_region_client::Region;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::MotionEventView;
use native_framework::native_rect::Rect;
use native_framework::native_window_manager_policy_constants::PointerEventListener;
use native_monitor_client::Monitor;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, Weak};

const TYPE_NOT_SPECIFIED: i32 = 1;
const TYPE_HORIZONTAL_DOUBLE_ARROW: i32 = 1014;
const TYPE_VERTICAL_DOUBLE_ARROW: i32 = 1015;
const TYPE_TOP_RIGHT_DIAGONAL_DOUBLE_ARROW: i32 = 1016;
const TYPE_TOP_LEFT_DIAGONAL_DOUBLE_ARROW: i32 = 1017;
const ACTION_DOWN: i32 = 0;
const ACTION_HOVER_MOVE: i32 = 7;
const ACTION_HOVER_ENTER: i32 = 9;
const ACTION_HOVER_EXIT: i32 = 10;

/// The exact per-display listener instance registered first by DisplayContent. The
/// original Java strong back-references form a GC-collectable cycle; Rust's Weak links
/// keep the same live WMS/DisplayContent objects without retaining a removed display.
pub(in crate::window_manager) struct TaskTapPointerEventListener {
    touch_exclude_region: Mutex<Region>,
    monitor: Monitor,
    service: Weak<WindowManagerService>,
    display: Weak<DisplayContent>,
    pointer_icon_type: AtomicI32,
}

impl TaskTapPointerEventListener {
    fn excludes(&self, x: i32, y: i32) -> bool {
        self.touch_exclude_region.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).contains(x, y)
    }

    fn set_pointer_icon(&self, icon: i32, x: i32, y: i32) -> Result<(), CallbackFailure> {
        if self.pointer_icon_type.swap(icon, Ordering::Relaxed) == icon {
            return Ok(());
        }
        if icon == TYPE_NOT_SPECIFIED {
            let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            return service.post_restore_pointer_icon(display, x, y);
        }
        native_framework::native_input_manager_global::set_pointer_icon_type(icon)
    }

    fn hover_pointer(&self, x: i32, y: i32) -> Result<(), CallbackFailure> {
        if self.excludes(x, y) {
            return self.set_pointer_icon(TYPE_NOT_SPECIFIED, x, y);
        }
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let icon = if let Some(task) = display.find_task_for_resize_point(x, y)? {
            resize_icon(task.dim_bounds_for_input()?, x, y)
        } else {
            TYPE_NOT_SPECIFIED
        };
        self.set_pointer_icon(icon, x, y)
    }

    pub(in crate::window_manager) fn set_touch_exclude_region(&self, region: &Region) {
        let _monitor=self.monitor.enter();
        self.touch_exclude_region.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).set(region);
    }
    /// `new Region()` precedes the constructor body; the region and icon type
    /// belong to this listener, not the WMS or DisplayContent.
    pub(in crate::window_manager) fn new(
        service: &Arc<WindowManagerService>,
        display: &Arc<DisplayContent>,
    ) -> Arc<Self> {
        Arc::new(Self {
            touch_exclude_region: Mutex::new(Region::new()),
            monitor: Monitor::new(),
            service: Arc::downgrade(service),
            display: Arc::downgrade(display),
            pointer_icon_type: AtomicI32::new(TYPE_NOT_SPECIFIED),
        })
    }
}

impl PointerEventListener for TaskTapPointerEventListener {
    fn diagnostic_string(&self)->String{
        format!("com.android.server.wm.TaskTapPointerEventListener@{:x}",self as *const Self as usize as u32)
    }
    fn on_pointer_event(self: std::sync::Arc<Self>, motion: &std::sync::Arc<native_framework::native_motion_event::MotionEvent>) -> Result<(), CallbackFailure> {
        let event=unsafe{MotionEventView::from_borrowed(motion.borrowed_native_for_dispatch())};
        match event.action_masked() {
            ACTION_DOWN => {
                let (x,y)=if event.source()==0x2002{(event.cursor_x() as i32,event.cursor_y() as i32)}else{
                    let point=motion.point(0)?;
                    (point.x as i32,point.y as i32)
                };
                let _monitor=self.monitor.enter();
                if !self.excludes(x,y){
                    let service=self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let display=self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    service.task_positioning_for_input()?.handle_tap_outside_task(display,x,y)?;
                }
                Ok(())
            }
            ACTION_HOVER_ENTER | ACTION_HOVER_MOVE => {
                let point = motion.point(0)?;
                self.hover_pointer(point.x as i32, point.y as i32)
            }
            ACTION_HOVER_EXIT => {
                let point = motion.point(0)?;
                self.set_pointer_icon(TYPE_NOT_SPECIFIED, point.x as i32, point.y as i32)
            }
            _ => Ok(()), // Original switch has no other action case.
        }
    }
}

fn resize_icon(bounds: Rect, x: i32, y: i32) -> i32 {
    if bounds.is_empty() || bounds.contains_point(x, y) {
        return TYPE_NOT_SPECIFIED;
    }
    if x < bounds.left {
        return if y < bounds.top { TYPE_TOP_LEFT_DIAGONAL_DOUBLE_ARROW }
            else if y > bounds.bottom { TYPE_TOP_RIGHT_DIAGONAL_DOUBLE_ARROW }
            else { TYPE_HORIZONTAL_DOUBLE_ARROW };
    }
    if x > bounds.right {
        return if y < bounds.top { TYPE_TOP_RIGHT_DIAGONAL_DOUBLE_ARROW }
            else if y > bounds.bottom { TYPE_TOP_LEFT_DIAGONAL_DOUBLE_ARROW }
            else { TYPE_HORIZONTAL_DOUBLE_ARROW };
    }
    if y < bounds.top || y > bounds.bottom {
        TYPE_VERTICAL_DOUBLE_ARROW
    } else {
        TYPE_NOT_SPECIFIED
    }
}
