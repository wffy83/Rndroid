// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original EditorTouchState value state. Events are borrowed and never retained.
#[allow(dead_code)]
#[derive(Default)]
pub(super) struct EditorTouchState {
    last_down_x: f32, last_down_y: f32, last_down_millis: i64,
    last_up_x: f32, last_up_y: f32, last_up_millis: i64,
    is_on_handle: bool, multi_tap_status: i32, multi_tap_same_area: bool,
    moved_enough_for_drag: bool, initial_drag_xy_ratio: f32,
}
impl EditorTouchState {
    pub(super) fn down_position(&self) -> [f32; 2] { [self.last_down_x, self.last_down_y] }
    pub(super) fn multi_tap_in_same_area(&self) -> bool { self.multi_tap_same_area }
    pub(super) fn on_handle(&self) -> bool { self.is_on_handle }
    pub(super) fn moved_enough(&self) -> bool { self.moved_enough_for_drag }
    pub(super) fn drag_ratio(&self) -> f32 { self.initial_drag_xy_ratio }
    pub fn distance_within(x1: f32, y1: f32, x2: f32, y2: f32, maximum: i32) -> bool {
        let dx = x2 - x1;
        let dy = y2 - y1;
        dx * dx + dy * dy <= maximum.wrapping_mul(maximum) as f32
    }
    pub fn update(&mut self, event: &crate::native_motion_event::MotionEvent,
        config: &crate::native_view_configuration::ViewConfiguration) -> Result<(), native_handler_runtime::CallbackFailure> {
        use crate::native_input_event::InputEvent;
        match event.action_masked() {
            0 => {
                let mouse = event.source() & 0x2002 == 0x2002;
                let since_up = event.event_time().wrapping_sub(self.last_up_millis);
                let previous_duration = self.last_up_millis.wrapping_sub(self.last_down_millis);
                let timeout = i64::from(crate::native_view_configuration::ViewConfiguration::double_tap_timeout());
                if since_up <= timeout && previous_duration <= timeout
                    && (self.multi_tap_status == 1 || (self.multi_tap_status == 2 && mouse)) {
                    self.multi_tap_status = if self.multi_tap_status == 1 { 2 } else { 3 };
                    self.multi_tap_same_area = Self::distance_within(self.last_down_x, self.last_down_y,
                        event.point(0)?.x, event.point(0)?.y, config.scaled_double_tap_slop());
                } else {
                    self.multi_tap_status = 1;
                    self.multi_tap_same_area = false;
                }
                self.last_down_x = event.point(0)?.x;
                self.last_down_y = event.point(0)?.y;
                self.last_down_millis = event.event_time();
                self.moved_enough_for_drag = false;
                self.initial_drag_xy_ratio = 0.0;
            }
            1 => {
                self.last_up_x = event.point(0)?.x;
                self.last_up_y = event.point(0)?.y;
                self.last_up_millis = event.event_time();
                self.moved_enough_for_drag = false;
                self.initial_drag_xy_ratio = 0.0;
            }
            2 => if !self.moved_enough_for_drag {
                let dx = event.point(0)?.x - self.last_down_x;
                let dy = event.point(0)?.y - self.last_down_y;
                let distance = dx * dx + dy * dy;
                let slop = config.scaled_touch_slop();
                self.moved_enough_for_drag = distance > slop.wrapping_mul(slop) as f32;
                if self.moved_enough_for_drag {
                    self.initial_drag_xy_ratio = if dy == 0.0 { f32::MAX } else { (dx / dy).abs() };
                }
            },
            3 => {
                self.last_down_millis = 0;
                self.last_up_millis = 0;
                self.multi_tap_status = 0;
                self.multi_tap_same_area = false;
                self.moved_enough_for_drag = false;
                self.initial_drag_xy_ratio = 0.0;
            }
            _ => {},
        }
        Ok(())
    }

    pub fn xy_ratio(angle: i32) -> f32 {
        if angle <= 0 { return 0.0; }
        if angle >= 90 { return f32::MAX; }
        crate::native_java_math_sdk::tan(crate::native_java_math_sdk::to_radians(angle as f64)) as f32
    }
}
