// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original private SpringLoadedDragController and Alarm construction.
use crate::{alarm::{Alarm,OnAlarmListener},launcher::Launcher,
    cell_layout::CellLayout};
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewMember;
use std::{cell::RefCell,rc::{Rc,Weak}};

pub(crate) struct SpringLoadedDragController{
    alarm:Alarm,
    screen:RefCell<Option<ViewMember<CellLayout>>>,
    launcher:Weak<Launcher>,
}
impl SpringLoadedDragController{
    pub(crate) fn new(launcher:&Rc<Launcher>)->Result<Rc<Self>,CallbackFailure>{
        // The actual original field sequence is launcher, new Alarm, then its
        // same enclosing listener. The private backedge cannot escape by itself;
        // Workspace owns this controller and every operation has that full root.
        let same=Rc::downgrade(launcher);
        let alarm=Alarm::new()?;
        let this=Rc::new(Self{alarm,screen:RefCell::new(None),launcher:same});
        this.alarm.set_on_alarm_listener(Rc::new(Listener(Rc::downgrade(&this))));
        Ok(this)
    }
    pub(crate) fn cancel(&self){self.alarm.cancel_alarm();}
}
struct Listener(Weak<SpringLoadedDragController>);
impl OnAlarmListener for Listener{
    unsafe fn on_alarm(&self,_alarm:&Alarm)->Result<(),CallbackFailure>{
        let this=self.0.upgrade().ok_or_else(||crate::boundary(
            "SpringLoadedDragController listener escaped its original private Workspace field"))?;
        if this.screen.borrow().is_some(){
            return Err(crate::boundary("SpringLoadedDragController selected hover/snap path is not paired"));
        }
        this.launcher.upgrade().ok_or_else(||crate::boundary(
            "SpringLoadedDragController escaped the same Activity source"))?.drag_controller()?.cancel_drag()
    }
}
