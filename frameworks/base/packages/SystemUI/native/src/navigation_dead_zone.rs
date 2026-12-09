// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NavigationBarView's DeadZone and the owning NavigationBar gesture stream.
use crate::navigation_bar::layout_ids as ids;
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use native_system_resources_client::ResourceReadError;
use native_throwable_sdk::null_pointer_failure;
use native_view_client::View;
use std::{cell::Cell, rc::Rc};

const ACTION_DOWN: i32 = 0;
const ACTION_UP: i32 = 1;
const ACTION_CANCEL: i32 = 3;
const ACTION_OUTSIDE: i32 = 4;
const TOOL_TYPE_MOUSE: i32 = 3;

/// Original per-display controller and window effects used by the DeadZone.
pub(crate) trait DeadZoneController {
    fn touch_auto_dim(&self, display: i32) -> Result<(), CallbackFailure>;
    fn set_slippery(&self, slippery: bool) -> Result<(), CallbackFailure>;
    fn update_slippery(&self) -> Result<(), CallbackFailure>;
}

#[derive(Clone, Copy)]
struct Settings {
    hold: i32,
    decay: i32,
    min: i32,
    max: i32,
    vertical: bool,
    rotation: i32,
}

pub(crate) struct DeadZone {
    display: i32,
    controller: Rc<dyn DeadZoneController>,
    settings: Cell<Settings>,
    last_poke: Cell<i64>,
    consuming: Cell<bool>,
}

impl DeadZone {
    pub(crate) fn new(view: &View, display: i32, controller: Rc<dyn DeadZoneController>)
        -> Result<Rc<Self>, CallbackFailure> {
        let settings = Self::settings(view, 0)?;
        Ok(Rc::new(Self { display, controller,
            settings: Cell::new(settings), last_poke: Cell::new(0), consuming: Cell::new(false) }))
    }

    fn settings(view: &View, rotation: i32) -> Result<Settings, CallbackFailure> {
        let resources = view.context()?.resources()?.ok_or_else(null_pointer_failure)?;
        let read = |id| resources.integer(id).map_err(ResourceReadError::into_callback_failure);
        let dimension = |id| resources.dimension(id).map_err(ResourceReadError::into_callback_failure);
        Ok(Settings {
            hold: read(ids::DEAD_ZONE_HOLD)?,
            decay: read(ids::DEAD_ZONE_DECAY)?,
            min: dimension(ids::DEAD_ZONE_MIN)?,
            max: dimension(ids::DEAD_ZONE_MAX)?,
            vertical: read(ids::DEAD_ZONE_ORIENTATION)? == 1,
            rotation,
        })
    }

    pub(crate) fn on_configuration_changed(&self, view: &View, rotation: i32)
        -> Result<(), CallbackFailure> {
        self.settings.set(Self::settings(view, rotation)?);
        Ok(())
    }

    fn size(&self, now: i64) -> i32 {
        let settings = self.settings.get();
        if settings.max == 0 {
            return 0;
        }
        let since = now.wrapping_sub(self.last_poke.get());
        if since > i64::from(settings.hold.wrapping_add(settings.decay)) {
            return settings.min;
        }
        if since < i64::from(settings.hold) {
            return settings.max;
        }
        let fraction = since.wrapping_sub(i64::from(settings.hold)) as f32 / settings.decay as f32;
        (settings.min.wrapping_sub(settings.max) as f32 * fraction + settings.max as f32) as i32
    }

    pub(crate) fn on_outside_touch(&self, event: BorrowedMotionEvent<'_>)
        -> Result<bool, CallbackFailure> {
        if event.tool_type(0)? == TOOL_TYPE_MOUSE {
            return Ok(false);
        }
        self.last_poke.set(event.event_time()?);
        Ok(true)
    }

    fn on_touch_event(&self, view: &View, event: BorrowedMotionEvent<'_>)
        -> Result<bool, CallbackFailure> {
        if event.tool_type(0)? == TOOL_TYPE_MOUSE {
            return Ok(false);
        }
        match event.action()? {
            ACTION_OUTSIDE => {
                self.last_poke.set(event.event_time()?);
                Ok(true)
            }
            ACTION_DOWN => {
                self.controller.touch_auto_dim(self.display)?;
                let size = self.size(event.event_time()?);
                let settings = self.settings.get();
                let x = event.x(0)?;
                let y = event.y(0)?;
                let consumed = if !settings.vertical {
                    y < size as f32
                } else if settings.rotation == 3 {
                    let [left, _, right, _] = view.bounds()?;
                    x > right.wrapping_sub(left).wrapping_sub(size) as f32
                } else {
                    x < size as f32
                };
                if consumed {
                    native_log_output::verbose_record(native_log_output::MAIN, "DeadZone",
                        &format!("consuming errant click: ({x},{y})"));
                }
                Ok(consumed)
            }
            _ => Ok(false),
        }
    }

    /// Original NavigationBar touch handler's stream state. The frame uses
    /// onTouchEvent directly for ACTION_OUTSIDE, so it never changes this state.
    pub(crate) fn should_consume(&self, view: &View, event: BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        let action = event.action()? & 0xff;
        if action == ACTION_DOWN {
            self.consuming.set(false);
        }
        if !self.on_touch_event(view, event)? && !self.consuming.get() {
            return Ok(false);
        }
        match action {
            ACTION_DOWN => {
                self.controller.set_slippery(true)?;
                self.consuming.set(true);
            }
            ACTION_CANCEL | ACTION_UP => {
                self.controller.update_slippery()?;
                self.consuming.set(false);
            }
            _ => {}
        }
        Ok(true)
    }
}
