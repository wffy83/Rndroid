// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Launcher SystemUiController; Window and flag authority stay in Frame.
use native_handler_runtime::CallbackFailure;
use native_window_client::{Window, WindowMember};
use std::cell::RefCell;
use std::rc::Rc;

/// Original BaseActivity.getSystemUiController on the actual enclosing Activity.
/// Implemented by that same Activity; not a process-global controller or lookup.
pub trait SystemUiControllerOwner {
    fn system_ui_controller(&self) -> Result<Rc<SystemUiController>, CallbackFailure>;
}

pub const UI_STATE_BASE_WINDOW: usize = 0;
pub const UI_STATE_SCRIM_VIEW: usize = 1;
pub const UI_STATE_WIDGET_BOTTOM_SHEET: usize = 2;
pub const UI_STATE_FULLSCREEN_TASK: usize = 3;
pub const UI_STATE_ALL_APPS: usize = 4;
pub const FLAG_LIGHT_NAV: i32 = 1;
pub const FLAG_DARK_NAV: i32 = 2;
pub const FLAG_LIGHT_STATUS: i32 = 4;
pub const FLAG_DARK_STATUS: i32 = 8;

pub struct SystemUiController {
    window: WindowMember,
    states: RefCell<[i32; 5]>,
}
impl SystemUiController {
    /// Same original mWindow, held inward in its enclosing Launcher field.
    pub fn new(window: Window) -> Result<Self, CallbackFailure> {
        Ok(Self { window: window.into_member()?, states: RefCell::new([0; 5]) })
    }

    pub fn update_light(&self, state: usize, light: bool) -> Result<(), CallbackFailure> {
        self.update(state, if light { FLAG_LIGHT_NAV | FLAG_LIGHT_STATUS }
            else { FLAG_DARK_NAV | FLAG_DARK_STATUS })
    }

    pub fn update(&self, state: usize, flags: i32) -> Result<(), CallbackFailure> {
        if state >= 5 { return Err(native_throwable_sdk::array_index_out_of_bounds(state as i32)); }
        {
            let mut states = self.states.borrow_mut();
            let current = &mut states[state];
            if *current == flags { return Ok(()); }
            *current = flags;
        }
        // The original field commit precedes getDecorView. No local RefCell
        // loan spans Window/View/Activity callbacks, including reentrant updates.
        let old = self.window.rooted()?.decor_view()?.system_ui_visibility()?;
        let mut new = old;
        for index in 0..5 {
            let state = self.states.borrow()[index];
            new = visibility_flags(state, new);
        }
        if new != old { self.window.rooted()?.decor_view()?.set_system_ui_visibility(new)?; }
        Ok(())
    }

    pub fn base_sysui_visibility(&self) -> Result<i32, CallbackFailure> {
        // Java evaluates the state array element before the Window getter.
        let state = self.states.borrow()[UI_STATE_BASE_WINDOW];
        let visibility = self.window.rooted()?.decor_view()?.system_ui_visibility()?;
        Ok(visibility_flags(state, visibility))
    }
}

fn visibility_flags(state: i32, mut current: i32) -> i32 {
    if state & FLAG_LIGHT_NAV != 0 { current |= 0x10; }
    else if state & FLAG_DARK_NAV != 0 { current &= !0x10; }
    if state & FLAG_LIGHT_STATUS != 0 { current |= 0x2000; }
    else if state & FLAG_DARK_STATUS != 0 { current &= !0x2000; }
    current
}
