// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original two-button controller construction on the same abstract fields.
use super::{abstract_state_change_touch_controller::{AbstractStateChangeFields,CancelState},
    single_axis_swipe_detector::{Direction,Listener}};
use crate::{launcher::Launcher,views::base_drag_layer::TouchController};
use native_handler_runtime::CallbackFailure;
use std::{cell::Cell,rc::{Rc,Weak}};
pub(crate) struct TwoButtonNavbarTouchController{
    inherited:AbstractStateChangeFields,is_transposed:Cell<bool>,
    _finish_fast_on_second_touch:Cell<bool>,_continuous_touch_count:Cell<i32>,
}
impl TwoButtonNavbarTouchController{
    pub fn new(launcher:&Rc<Launcher>)->Result<Rc<Self>,CallbackFailure>{
        // Original super argument is evaluated before Abstract's initializers.
        let direction=if launcher.device_profile()?.is_vertical_bar_layout(){Direction::Horizontal}else{Direction::Vertical};
        let this=Rc::new_cyclic(|same:&Weak<Self>|{let cancel:Weak<dyn CancelState>=same.clone();
            Self{inherited:AbstractStateChangeFields::zeroed(cancel),is_transposed:Cell::new(false),
                _finish_fast_on_second_touch:Cell::new(false),_continuous_touch_count:Cell::new(0)}});
        let listener:Rc<dyn Listener>=this.clone();
        this.inherited.initialize(launcher,Rc::downgrade(&listener),direction)?;
        // This is the original SECOND DeviceProfile getter, not cached above.
        this.is_transposed.set(launcher.device_profile()?.is_vertical_bar_layout());Ok(this)
    }
}
impl CancelState for TwoButtonNavbarTouchController{
    fn clear_state(&self)->Result<(),CallbackFailure>{Err(crate::boundary("TwoButtonNavbarTouchController active clearState is not paired"))}
}
impl Listener for TwoButtonNavbarTouchController{
    fn on_drag_start(&self,_start:bool,_displacement:f32)->Result<(),CallbackFailure>{Err(crate::boundary("TwoButtonNavbarTouchController active drag start is not paired"))}
    fn on_drag(&self,_displacement:f32,_orthogonal:f32,_event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{Err(crate::boundary("TwoButtonNavbarTouchController active drag is not paired"))}
    fn on_drag_end(&self,_velocity:f32)->Result<(),CallbackFailure>{Err(crate::boundary("TwoButtonNavbarTouchController active drag end is not paired"))}
}
impl TwoButtonNavbarTouchController {
    unsafe fn can_intercept(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
        let activity=self.inherited.launcher()?;
        let allowed=(||{
            if self.inherited.has_animation(){return Err(crate::boundary("TwoButtonNavbar active animation/finishFast path"));}
            if activity.top_open_floating_view(crate::abstract_floating_view::TYPE_ALL)?.is_some(){return Ok(false);}
            if event.edge_flags()?&256==0{return Ok(false);}
            if !self.is_transposed.get()&&activity.is_in_state(crate::launcher_state::LauncherState::Overview)?{return Ok(true);}
            activity.is_in_state(crate::launcher_state::LauncherState::Normal)
        })();
        let allowed=allowed?;
        if !allowed{self._continuous_touch_count.set(0);}
        Ok(allowed)
    }
}
impl TouchController for TwoButtonNavbarTouchController {
    fn on_controller_touch_event(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{self.inherited.on_touch(event)}
    fn on_controller_intercept_touch_event(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{unsafe{
        self.inherited.intercept(event,||self.can_intercept(event),|_,_|Err(crate::boundary("TwoButtonNavbar actual navbar target-state selection")))
    }}
}
