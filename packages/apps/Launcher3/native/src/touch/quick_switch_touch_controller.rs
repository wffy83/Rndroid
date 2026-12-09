// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original QuickSwitch / TransposedQuickSwitch construction. Rust flattens
//! their same original allocation; the actual selected constructor fact remains.
use super::{abstract_state_change_touch_controller::{AbstractStateChangeFields,CancelState},
    single_axis_swipe_detector::{Direction,Listener}};
use crate::{launcher::Launcher,views::base_drag_layer::TouchController};
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewMember;
use std::{cell::RefCell,rc::{Rc,Weak}};
pub(crate) struct QuickSwitchTouchController{
    inherited:AbstractStateChangeFields,overview_panel:RefCell<Option<ViewMember>>,
    // Constructor-issued same-image class fact, not an extra Android field.
    _transposed_class:bool,
}
impl QuickSwitchTouchController{
    pub fn new(launcher:&Rc<Launcher>)->Result<Rc<Self>,CallbackFailure>{Self::with_direction(launcher,Direction::Horizontal,false)}
    pub fn new_transposed(launcher:&Rc<Launcher>)->Result<Rc<Self>,CallbackFailure>{Self::with_direction(launcher,Direction::Vertical,true)}
    fn with_direction(launcher:&Rc<Launcher>,direction:Direction,transposed:bool)->Result<Rc<Self>,CallbackFailure>{
        let this=Rc::new_cyclic(|same:&Weak<Self>|{let cancel:Weak<dyn CancelState>=same.clone();
            Self{inherited:AbstractStateChangeFields::zeroed(cancel),overview_panel:RefCell::new(None),_transposed_class:transposed}});
        let listener:Rc<dyn Listener>=this.clone();
        this.inherited.initialize(launcher,Rc::downgrade(&listener),direction)?;
        let old=this.overview_panel.replace(launcher.overview_panel_member());drop(old);Ok(this)
    }
}
impl CancelState for QuickSwitchTouchController{
    fn clear_state(&self)->Result<(),CallbackFailure>{Err(crate::boundary("QuickSwitchTouchController active clearState is not paired"))}
}
impl Listener for QuickSwitchTouchController{
    fn on_drag_start(&self,_start:bool,_displacement:f32)->Result<(),CallbackFailure>{Err(crate::boundary("QuickSwitchTouchController active drag start is not paired"))}
    fn on_drag(&self,_displacement:f32,_orthogonal:f32,_event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{Err(crate::boundary("QuickSwitchTouchController active drag is not paired"))}
    fn on_drag_end(&self,_velocity:f32)->Result<(),CallbackFailure>{Err(crate::boundary("QuickSwitchTouchController active drag end is not paired"))}
}
impl QuickSwitchTouchController {
    fn can_intercept(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
        let activity=self.inherited.launcher()?;
        let allowed=(||{
            if self.inherited.has_animation(){return Ok(true);}
            if !activity.is_in_state(crate::launcher_state::LauncherState::Normal)?{return Ok(false);}
            if event.edge_flags()?&256==0{return Ok(false);}
            Err(crate::boundary("QuickSwitch actual DesktopTaskView class property query"))
        })();
        let allowed=allowed?;
        Ok(allowed)
    }
}
impl TouchController for QuickSwitchTouchController {
    fn on_controller_touch_event(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{self.inherited.on_touch(event)}
    fn on_controller_intercept_touch_event(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
        self.inherited.intercept(event,||self.can_intercept(event),|_,_|Err(crate::boundary("QuickSwitch actual navbar target-state selection")))
    }
}
