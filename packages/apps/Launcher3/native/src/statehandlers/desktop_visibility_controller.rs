// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DesktopVisibilityController's nullable-state-independent cold
//! construction and actual property-gated field changes. Referencing this
//! class neither binds SystemUI nor enables desktop mode.
use crate::launcher::Launcher;
use native_handler_runtime::CallbackFailure;
use std::{cell::Cell,rc::{Rc,Weak}};
pub struct DesktopVisibilityController{
    launcher:Weak<Launcher>,freeform_tasks_visible:Cell<bool>,in_overview_state:Cell<bool>,gesture_in_progress:Cell<bool>,
}
impl DesktopVisibilityController{
    pub fn new(launcher:&Rc<Launcher>)->Rc<Self>{Rc::new(Self{launcher:Rc::downgrade(launcher),
        freeform_tasks_visible:Cell::new(false),in_overview_state:Cell::new(false),gesture_in_progress:Cell::new(false)})}
    fn is_desktop_mode_supported(&self)->Result<bool,CallbackFailure>{
        Ok(native_system_properties_read_sdk::get_boolean("persist.wm.debug.desktop_mode",false)?
            ||native_system_properties_read_sdk::get_boolean("persist.wm.debug.desktop_mode_2",false)?)
    }
    pub fn are_freeform_tasks_visible(&self)->bool{self.freeform_tasks_visible.get()}
    pub fn is_gesture_in_progress(&self)->bool{self.gesture_in_progress.get()}
    pub fn set_gesture_in_progress(&self,value:bool)->Result<(),CallbackFailure>{
        if !self.is_desktop_mode_supported()?{return Ok(());}
        if value!=self.gesture_in_progress.get(){self.gesture_in_progress.set(value);}Ok(())
    }
    pub fn set_freeform_tasks_visible(&self,value:bool)->Result<(),CallbackFailure>{
        if !self.is_desktop_mode_supported()?{return Ok(());}
        if value==self.freeform_tasks_visible.get(){return Ok(());}
        self.freeform_tasks_visible.set(value);
        if value{self.set_launcher_views_visibility(4)?;if !self.in_overview_state.get(){self.mark_launcher_paused()?;}}
        else{self.set_launcher_views_visibility(0)?;self.mark_launcher_resumed()?;}Ok(())
    }
    pub fn set_overview_state_enabled(&self,value:bool)->Result<(),CallbackFailure>{
        if !self.is_desktop_mode_supported()?{return Ok(());}
        if value==self.in_overview_state.get(){return Ok(());}
        self.in_overview_state.set(value);
        if value{self.set_launcher_views_visibility(0)?;self.mark_launcher_resumed()?;}
        else if self.freeform_tasks_visible.get(){self.set_launcher_views_visibility(4)?;self.mark_launcher_paused()?;}Ok(())
    }
    fn set_launcher_views_visibility(&self,visibility:i32)->Result<(),CallbackFailure>{
        let launcher=self.launcher.upgrade().ok_or_else(||crate::boundary("same DesktopVisibilityController Activity source retired"))?;
        if let Some(view)=launcher.workspace_nullable(){view.rooted()?.view().set_visibility(visibility)?;}
        if let Some(view)=launcher.drag_layer_nullable(){view.rooted()?.view().set_visibility(visibility)?;}Ok(())
    }
    fn mark_launcher_paused(&self)->Result<(),CallbackFailure>{
        let current=Launcher::created_activity()?;
        if current.is_some(){return Err(crate::boundary("Desktop visible-task setPaused Activity flags are not paired"));}Ok(())
    }
    fn mark_launcher_resumed(&self)->Result<(),CallbackFailure>{
        let current=Launcher::created_activity()?;
        if current.is_some(){return Err(crate::boundary("Desktop visible-task isResumed/setResumed Activity flags are not paired"));}Ok(())
    }
}
