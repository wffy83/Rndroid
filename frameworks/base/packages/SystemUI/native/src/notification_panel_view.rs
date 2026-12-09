// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! NotificationPanelView and the lockscreen path of its original TouchHandler.

use crate::{keyguard_update_monitor::UserSession, resources::UNLOCK_FALSING_THRESHOLD,
    status_bar_keyguard_view_manager::StatusBarKeyguardViewManager};
use native_frame_layout_client::FrameLayout;
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use native_system_resources_client::{ResourceReadError, XmlParserSdkView};
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use native_velocity_tracker_client::VelocityTracker;
use native_view_client::{
    ConstructorContext, OwnedView, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides, ViewResult,
};
use native_view_configuration_client::ViewConfiguration;
use std::{cell::RefCell, sync::Weak};

pub(crate) const NAME: &str = "com.android.systemui.shade.NotificationPanelView";
const ACTION_DOWN: i32 = 0;
const ACTION_UP: i32 = 1;
const ACTION_MOVE: i32 = 2;
const ACTION_CANCEL: i32 = 3;
const ACTION_POINTER_DOWN: i32 = 5;
const ACTION_POINTER_UP: i32 = 6;
const MIN_VELOCITY_DP_PER_SECOND: f32 = 250.0;

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

#[derive(Default)]
pub(crate) struct Panel {
    touch: RefCell<Weak<StatusBarKeyguardViewManager>>,
    motion: RefCell<Option<Drag>>,
}

struct Drag {
    pointer: i32,
    user: UserSession,
    start: [f32; 2],
    slop: f32,
    falsing_threshold: f32,
    upwards_at_threshold: Option<bool>,
    distance: f32,
    velocity: VelocityTracker,
    tracking: bool,
}

impl Panel {
    fn manager(&self) -> Option<std::sync::Arc<StatusBarKeyguardViewManager>> {
        self.touch.borrow().upgrade()
    }

    fn retire_motion(&self) -> Result {
        let motion = self.motion.borrow_mut().take();
        motion.map_or(Ok(()), |motion| motion.velocity.recycle())
    }

    fn start(&self, view: &View, event: BorrowedMotionEvent<'_>) -> Result {
        let Some(manager) = self.manager() else {
            self.retire_motion()?;
            return Ok(());
        };
        self.cancel(&manager)?;
        let Some(user) = manager.lockscreen_swipe_session(true) else {
            return Ok(());
        };
        let [_, top, _, bottom] = view.bounds()?;
        let distance = (bottom - top) as f32;
        if distance <= 0.0 {
            return Ok(());
        }
        let down = [event.x(0)?, event.y(0)?];
        let pointer = event.pointer_id(0)?;
        let slop = ViewConfiguration::get(&view.context()?)?.scaled_touch_slop()? as f32;
        let falsing_threshold = view
            .resources()?
            .ok_or_else(null_pointer_failure)?
            .dimension(UNLOCK_FALSING_THRESHOLD)
            .map_err(ResourceReadError::into_callback_failure)? as f32;
        let velocity = VelocityTracker::obtain()?;
        if let Err(failure) = velocity.add_movement(Some(event)) {
            let _ = velocity.recycle();
            return Err(failure);
        }
        self.motion.replace(Some(Drag {
            pointer,
            user,
            start: down,
            slop,
            falsing_threshold,
            upwards_at_threshold: None,
            distance,
            velocity,
            tracking: false,
        }));
        Ok(())
    }

    fn on_move(&self, event: BorrowedMotionEvent<'_>) -> Result<bool> {
        let Some(manager) = self.manager() else {
            self.retire_motion()?;
            return Ok(false);
        };
        let update = {
            let mut state = self.motion.borrow_mut();
            let Some(drag) = state.as_mut() else {
                return Ok(false);
            };
            if manager.lockscreen_swipe_session(false) != Some(drag.user) {
                drop(state);
                self.retire_motion()?;
                return Ok(false);
            }
            let index = event.find_pointer_index(drag.pointer)?;
            if index < 0 {
                drop(state);
                self.cancel(&manager)?;
                return Ok(false);
            }
            drag.velocity.add_movement(Some(event))?;
            let x = event.x(index)?;
            let y = event.y(index)?;
            if !drag.tracking {
                let vertical = drag.start[1] - y;
                let horizontal = (x - drag.start[0]).abs();
                if vertical <= drag.slop || vertical <= horizontal {
                    return Ok(false);
                }
                drag.tracking = true;
                // Tracking starts from this point at the current panel height.
                drag.start = [x, y];
            }
            let delta = y - drag.start[1];
            drag.record_falsing(x, y);
            let fraction = (1.0 + delta / drag.distance).clamp(0.0, 1.0);
            (drag.user, fraction, delta)
        };
        manager.update_lockscreen_swipe(update.0, update.1, true, update.2)?;
        Ok(true)
    }

    fn cancel(&self, manager: &StatusBarKeyguardViewManager) -> Result {
        let retired = self.motion.borrow_mut().take();
        let Some(retired) = retired else {
            return Ok(());
        };
        let result = if retired.tracking {
            manager.finish_lockscreen_swipe(retired.user, false)
        } else {
            Ok(())
        };
        result.and(retired.velocity.recycle())
    }

    fn finish(&self, view: &View, event: BorrowedMotionEvent<'_>) -> Result {
        let retired = self.motion.borrow_mut().take();
        let Some(drag) = retired else {
            return Ok(());
        };
        let manager = self.manager();
        let settled = (|| {
            if !drag.tracking {
                return Ok(());
            }
            let Some(manager) = manager.as_ref() else {
                return Ok(());
            };
            if manager.lockscreen_swipe_session(false) != Some(drag.user) {
                return Ok(());
            }
            let index = event.find_pointer_index(drag.pointer)?;
            if index < 0 {
                return manager.finish_lockscreen_swipe(drag.user, false);
            }
            drag.velocity.add_movement(Some(event))?;
            let configuration = ViewConfiguration::get(&view.context()?)?;
            drag.velocity
                .compute_current_velocity(1_000, configuration.scaled_maximum_fling_velocity()? as f32)?;
            let vx = drag.velocity.x_velocity(drag.pointer)?;
            let vy = drag.velocity.y_velocity(drag.pointer)?;
            let y = event.y(index)?;
            let x = event.x(index)?;
            let vertical = y - drag.start[1];
            let fraction = (1.0 + vertical / drag.distance).clamp(0.0, 1.0);
            // The original distance/direction check used when no classifier handles the gesture.
            let passes_falsing = drag
                .upwards_at_threshold
                .is_some_and(|upwards| upwards || drag.is_direction_upwards(x, y));
            let density = view
                .resources()?
                .ok_or_else(null_pointer_failure)?
                .density()
                .map_err(ResourceReadError::into_callback_failure)?;
            let collapse = if vx.hypot(vy) < MIN_VELOCITY_DP_PER_SECOND * density {
                fraction <= 0.5
            } else {
                vy <= 0.0
            };
            manager.finish_lockscreen_swipe(drag.user, collapse && passes_falsing)
        })();
        if settled.is_err() && drag.tracking {
            if let Some(manager) = manager {
                if let Err(failure) = manager.finish_lockscreen_swipe(drag.user, false) {
                    native_log_output::warning_record(native_log_output::MAIN, "NotificationPanelView",
                        &format!("Could not reset the interrupted lockscreen drag: {failure}"));
                }
            }
        }
        settled.and(drag.velocity.recycle())
    }
}

impl Drag {
    fn is_direction_upwards(&self, x: f32, y: f32) -> bool {
        let upwards = self.start[1] - y;
        upwards > 0.0 && upwards >= (x - self.start[0]).abs()
    }

    fn record_falsing(&mut self, x: f32, y: f32) {
        if self.start[1] - y >= self.falsing_threshold {
            self.upwards_at_threshold = Some(self.is_direction_upwards(x, y));
        }
    }
}

/// Original FrameLayout subclass from status_bar_expanded.xml. The window
/// supplies the TouchHandler before it accepts keyguard gestures.
pub(crate) fn construct(context: &ConstructorContext, attrs: &XmlParserSdkView) -> Result<ViewResult> {
    let name: Vec<_> = NAME.encode_utf16().collect();
    let declaration = CLASS.declare::<PanelCallbacks>(Panel::default(), NAME);
    let view = FrameLayout::new_subclass(context, Some(attrs), &name, declaration)?;
    view.view().set_will_not_draw(true)?;
    Ok(view)
}

pub(crate) fn admit(view: ViewResult) -> Result<OwnedView<Panel>> {
    CLASS.own(view)?.ok_or_else(|| class_cast_message(None))
}

pub(crate) fn bind(view: &OwnedView<Panel>, manager: Weak<StatusBarKeyguardViewManager>) -> Result {
    let fields = view.fields();
    fields.touch.replace(manager);
    fields.retire_motion()
}

pub(crate) fn reset(view: &OwnedView<Panel>) -> Result {
    view.fields().retire_motion()
}

static CLASS: ViewClass<Panel> = ViewClass::new();

struct PanelCallbacks;

impl ViewOverrides<Panel> for PanelCallbacks {
    const CALLBACKS: ViewCallbacks<Panel> = ViewCallbacks {
        intercept_touch_event: Some(intercept),
        on_touch_event: Some(on_touch),
        on_detached_from_window: Some(detached),
        ..ViewCallbacks::INHERITED
    };
}

fn intercept(entry: ViewCallback<'_, Panel>, event: BorrowedMotionEvent<'_>) -> Result<bool> {
    let view = entry.view();
    let fields = entry.fields();
    match event.action_masked()? {
        ACTION_DOWN => {
            fields.start(view, event)?;
        }
        ACTION_MOVE if fields.on_move(event)? => return Ok(true),
        ACTION_UP | ACTION_POINTER_DOWN | ACTION_POINTER_UP | ACTION_CANCEL => {
            if let Some(manager) = fields.manager() {
                fields.cancel(&manager)?;
            } else {
                fields.retire_motion()?;
            }
        }
        _ => (),
    }
    view.super_on_intercept_touch_event(event)
}

fn on_touch(entry: ViewCallback<'_, Panel>, event: BorrowedMotionEvent<'_>) -> Result<bool> {
    let view = entry.view();
    let fields = entry.fields();
    if fields.motion.borrow().is_none() {
        return view.super_on_touch_event(event);
    }
    match event.action_masked()? {
        ACTION_DOWN => Ok(true),
        ACTION_MOVE => {
            fields.on_move(event)?;
            Ok(true)
        }
        ACTION_UP => {
            fields.finish(view, event)?;
            Ok(true)
        }
        ACTION_POINTER_DOWN | ACTION_POINTER_UP | ACTION_CANCEL => {
            if let Some(manager) = fields.manager() {
                fields.cancel(&manager)?;
            } else {
                fields.retire_motion()?;
            }
            Ok(true)
        }
        _ => Ok(true),
    }
}

fn detached(entry: ViewCallback<'_, Panel>) -> Result {
    entry.fields().retire_motion().and(entry.view().on_detached_from_window_super())
}
