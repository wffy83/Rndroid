// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CheckLongPressHelper(this, null), on the actual View/Handler owner.
//! The private final helper is owned by BubbleTextView. Its cached Runnable binds inward
//! with Weak; View.postDelayed accepts the same complete enclosing View at queue escape.
use native_handler_runtime::{CallbackFailure,CallbackToken,RunnableAction};
use native_motion_event_client::{BorrowedMotionEvent,MotionEvent};
use native_view_client::{View,ViewResult,ViewWeak};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak}};

pub struct CheckLongPressHelper{
    view:ViewWeak,slop:f32,long_press_timeout_factor:Cell<f32>,
    has_performed_long_press:Cell<bool>,is_in_mouse_right_click:Cell<bool>,
    pending:RefCell<Option<Rc<CheckTask>>>,
}
struct CheckTask{helper:Weak<CheckLongPressHelper>,token:CallbackToken}
struct MouseUp{view:ViewWeak,event:MotionEvent}
impl CheckLongPressHelper{
    /// Same constructor Context/ViewConfiguration read; no Handler or task is allocated yet.
    pub fn new(view:&ViewResult)->Result<Rc<Self>,CallbackFailure>{
        let weak=view.weak_binding()?;let context=view.view().context()?;
        let config=native_view_configuration_client::ViewConfiguration::get(&context)?;
        let slop=config.scaled_touch_slop()? as f32;
        Ok(Rc::new(Self{view:weak,slop,long_press_timeout_factor:Cell::new(0.75),
            has_performed_long_press:Cell::new(false),is_in_mouse_right_click:Cell::new(false),pending:RefCell::new(None)}))
    }
    pub fn set_long_press_timeout_factor(&self,value:f32){self.long_press_timeout_factor.set(value);}
    pub fn has_performed_long_press(&self)->bool{self.has_performed_long_press.get()}
    pub unsafe fn on_touch(self:&Rc<Self>,view:&View,event:BorrowedMotionEvent<'_>)->Result<(),CallbackFailure>{
        match event.action()?{
            0=>{
                unsafe { self.cancel_long_press(view) }?;
                if crate::util::touch_util::is_mouse_right_click_down_or_move(event)?{
                    self.is_in_mouse_right_click.set(true);unsafe { self.trigger_long_press() }?;
                    if let Some(handler)=view.handler()?{
                        let action_up=event.copy()?;action_up.borrowed().set_action(1)?;
                        let task=Rc::new(MouseUp{view:self.view.clone(),event:action_up});
                        let source = self.view.rooted()?.shared_callback_source();
                        let _accepted = handler.post_front_local(task, CallbackToken::new(), &source)?;
                    }
                    return Ok(());
                }
                unsafe { self.post_check(view) }?;
                if stylus_button(event)?{unsafe { self.trigger_long_press() }?;}
            },
            1|3=>unsafe { self.cancel_long_press(view) }?,
            2=>{
                if self.is_in_mouse_right_click.get()
                    ||!crate::utilities::Utilities::point_in_view(view,event.x(0)?,event.y(0)?,self.slop)?{
                    unsafe { self.cancel_long_press(view) }?;
                }else{let pending=self.pending.borrow().is_some();if pending&&stylus_button(event)?{unsafe { self.trigger_long_press() }?;}}
            },_=>{},
        }Ok(())
    }
    unsafe fn post_check(self:&Rc<Self>,view:&View)->Result<(),CallbackFailure>{
        self.has_performed_long_press.set(false);
        let existing=self.pending.borrow().clone();
        let task=match existing{Some(task)=>task,None=>{
            let task=Rc::new(CheckTask{helper:Rc::downgrade(self),token:CallbackToken::new()});
            let old=self.pending.replace(Some(task.clone()));drop(old);task
        }};
        let delay=(native_view_configuration_client::ViewConfiguration::long_press_timeout()? as f32*self.long_press_timeout_factor.get())as i64;
        let token = task.token;
        let _accepted = view.post_delayed_local(task, token, delay)?;
        Ok(())
    }
    pub unsafe fn cancel_long_press(&self,view:&View)->Result<(),CallbackFailure>{
        self.is_in_mouse_right_click.set(false);self.has_performed_long_press.set(false);unsafe { self.clear_callbacks(view) }
    }
    unsafe fn clear_callbacks(&self,view:&View)->Result<(),CallbackFailure>{
        let task=self.pending.borrow().clone();
        if let Some(task)=task{
            let token = task.token;
            let _removed = view.remove_local_callbacks(task, token)?;
            // Original normal-only null assignment; rejection/failure does not silently clear.
            let old=self.pending.replace(None);drop(old);
        }Ok(())
    }
    unsafe fn trigger_long_press(&self)->Result<(),CallbackFailure>{
        let root=self.view.rooted()?;let view=root.view();
        if view.parent()?.is_some()&&view.has_window_focus()?&&!view.is_pressed()?&&!self.has_performed_long_press.get(){
            let handled=view.perform_long_click()?;
            if handled{view.set_pressed(false)?;self.has_performed_long_press.set(true);}
            unsafe { self.clear_callbacks(view) }?;
        }Ok(())
    }
}
fn stylus_button(event:BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
    Ok(event.tool_type(0)?==2&&event.is_button_pressed(2)?)
}
impl RunnableAction for CheckTask {
    fn run(&self) -> Result<(), CallbackFailure> {
        let helper = self.helper.upgrade()
            .ok_or_else(|| crate::boundary("CheckLongPressHelper lost its original accepted enclosing View"))?;
        unsafe { helper.trigger_long_press() }
    }
}
impl RunnableAction for MouseUp {
    fn run(&self) -> Result<(), CallbackFailure> {
        let view = self.view.rooted()?;
        let root = view.view().root_view()?;
        let _handled = root.view().dispatch_touch_event(self.event.borrowed())?;
        self.event.clone().recycle()
    }
}
