// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Dispatches the workspace swipe to the current SystemUI Binder peer.
use crate::{launcher::Launcher,quickstep::system_ui_proxy::SystemUiProxy,
    views::base_drag_layer::TouchController};
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use std::{cell::{Cell,RefCell},collections::HashMap,rc::{Rc,Weak},sync::Arc};

const FLAG_SLIPPERY: i32 = 0x20000000;

pub(crate) struct StatusBarTouchController{
    launcher:Weak<Launcher>,system_ui_proxy:Arc<SystemUiProxy>,touch_slop:f32,
    last_action:Cell<i32>,down_events:RefCell<HashMap<i32,[f32;2]>>,can_intercept:Cell<bool>,
}
impl StatusBarTouchController{
    pub fn new(launcher:&Rc<Launcher>)->Result<Rc<Self>,CallbackFailure>{
        let proxy=SystemUiProxy::get_for_launcher(launcher)?;
        let configuration=native_view_configuration_client::ViewConfiguration::get(&launcher.base.constructor_context()?)?;
        let slop=2i32.wrapping_mul(configuration.scaled_touch_slop()?)as f32;
        let events=RefCell::new(HashMap::new());
        Ok(Rc::new(Self{launcher:Rc::downgrade(launcher),system_ui_proxy:proxy,touch_slop:slop,
            last_action:Cell::new(0),down_events:events,can_intercept:Cell::new(false)}))
    }
}
impl StatusBarTouchController {
    fn activity(&self) -> Result<Rc<Launcher>, CallbackFailure> {
        self.launcher.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn dispatch(&self, event: BorrowedMotionEvent<'_>) -> Result<(), CallbackFailure> {
        if self.system_ui_proxy.is_active() {
            self.last_action.set(event.action_masked()?);
            self.system_ui_proxy.on_status_bar_motion_event(event)?;
        }
        Ok(())
    }

    unsafe fn can_intercept(&self,event:BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
        let activity=self.activity()?;
        let mask=(1<<2)|(1<<4)|(1<<3)|(1<<5)|(1<<6)|(1<<11)|(1<<10);
        if !activity.is_in_state(crate::launcher_state::LauncherState::Normal)?||activity.top_open_floating_view(mask)?.is_some(){return Ok(false);}
        let profile=activity.device_profile()?;let layer=activity.drag_layer()?.rooted()?;let bounds=layer.view().bounds()?;
        if event.y(0)?>bounds[3].wrapping_sub(bounds[1]).wrapping_sub(profile.insets()[3])as f32{return Ok(false);}
        Ok(self.system_ui_proxy.is_active())
    }
    fn store_down(&self,id:i32,point:[f32;2])->Result<(),CallbackFailure>{
        // This private integer->coordinate map has no escaping PointF aliases.
        let mut values=self.down_events.borrow_mut();
        if !values.contains_key(&id){values.try_reserve(1).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;}
        values.insert(id,point);Ok(())
    }
}
impl TouchController for StatusBarTouchController {
    fn on_controller_touch_event(&self,event:BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
        if matches!(event.action()?, 1 | 3) {
            let launcher = self.activity()?;
            let window = launcher.base.window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let dispatched = self.dispatch(event).and_then(|()|
                launcher.stats_log_manager()?.log_workspace_notification_swipe());
            dispatched.and(window.clear_flags(FLAG_SLIPPERY))?;
        }
        Ok(true)
    }
    fn on_controller_intercept_touch_event(&self,event:BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{unsafe{
        let action=event.action_masked()?;let index=event.action_index()?;let id=event.pointer_id(index)?;
        if action==0{
            self.can_intercept.set(self.can_intercept(event)?);
            if !self.can_intercept.get(){return Ok(false);}
            self.down_events.borrow_mut().clear();self.store_down(id,[event.x(0)?,event.y(0)?])?;
        }else if action==5{self.store_down(id,[event.x(index)?,event.y(index)?])?;}
        if !self.can_intercept.get(){return Ok(false);}
        if action==2{
            let point=self.down_events.borrow().get(&id).copied().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let dy=event.y(index)?-point[1];let dx=event.x(index)?-point[0];
            if dy>self.touch_slop&&dy>dx.abs()&&event.pointer_count()?==1{
                let window = self.activity()?.base.window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                event.set_action(0)?;
                self.dispatch(event)?;
                window.add_flags(FLAG_SLIPPERY)?;
                return Ok(true);
            }
            if dx.abs()>self.touch_slop{self.can_intercept.set(false);}
        }
        Ok(false)
    }}
}
