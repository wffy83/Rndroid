// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PagedView's pointer state and the real Frame VelocityTracker/OverScroller.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{PagedView, PagedViewHost, ScrollAction};
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent as Event;
use native_velocity_tracker_client::VelocityTracker;
use native_view_client::View;

pub(super) fn round(value:f32)->i32 { (f64::from(value)+0.5).floor() as i32 }
impl PagedView {
    pub fn is_handling_touch(&self)->bool { self.is_being_dragged.get() }
    pub fn touch_slop(&self)->i32 { self.touch_slop.get() }
    pub(super) fn edge<T>(&self,left:bool,read:impl FnOnce(&super::EdgeEffect)->Result<T,CallbackFailure>)
        ->Result<T,CallbackFailure>{
        let value=if left{self.edge_glow_left.borrow()}else{self.edge_glow_right.borrow()};
        read(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
    fn tracker(&self)->Result<VelocityTracker,CallbackFailure>{
        self.velocity_tracker.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn acquire_tracker(&self,event:Event<'_>)->Result<(),CallbackFailure>{
        if self.velocity_tracker.borrow().is_none(){
            let tracker=VelocityTracker::obtain()?;
            let old=self.velocity_tracker.replace(Some(tracker));drop(old);
        }
        self.tracker()?.add_movement(Some(event))
    }
    fn release_tracker(&self)->Result<(),CallbackFailure>{
        if self.velocity_tracker.borrow().is_some(){
            self.tracker()?.clear()?;
            self.tracker()?.recycle()?;
            let old=self.velocity_tracker.take();drop(old);
        }
        Ok(())
    }
    pub(crate) fn reset_touch_state(&self)->Result<(),CallbackFailure>{
        self.release_tracker()?;
        self.is_being_dragged.set(false);self.active_pointer_id.set(-1);Ok(())
    }
    fn gesture_primary(&self, event: Event<'_>, index: i32) -> Result<f32, CallbackFailure> {
        if self.primary_axis.get() == 0 { event.x(index) } else { event.y(index) }
    }
    fn remember_down(&self,event:Event<'_>)->Result<(),CallbackFailure>{
        self.down_motion.set([event.x(0)?,event.y(0)?]);
        self.down_primary.set(self.gesture_primary(event, 0)?);self.last_motion.set(self.down_primary.get() as i32);
        self.total_motion.set(0.);self.allow_easy_fling.set(false);
        self.active_pointer_id.set(event.pointer_id(0)?);Ok(())
    }
    fn secondary_pointer_up(&self,event:Event<'_>)->Result<(),CallbackFailure>{
        let index=event.action_index()?;
        if event.pointer_id(index)?==self.active_pointer_id.get(){
            let next=if index==0{1}else{0};
            self.down_primary.set(self.gesture_primary(event, next)?);self.last_motion.set(self.down_primary.get() as i32);
            self.active_pointer_id.set(event.pointer_id(next)?);
            if self.velocity_tracker.borrow().is_some(){self.tracker()?.clear()?;}
        }
        Ok(())
    }
    pub fn intercept_touch(&self,view:&View,host:&dyn PagedViewHost,event:Event<'_>)
        ->Result<bool,CallbackFailure>{
        if view.child_count()?<=0{return Ok(false);}
        self.acquire_tracker(event)?;
        let action=event.action()?;
        if action==2&&self.is_being_dragged.get(){return Ok(true);}
        match action&255 {
            2=>{if self.active_pointer_id.get()!=-1{host.determine_scrolling_start(view,event)?;}},
            0=>{self.remember_down(event)?;host.update_dragged_on_down(view,event)?;},
            1|3=>self.reset_touch_state()?,
            6=>{self.secondary_pointer_up(event)?;self.release_tracker()?;},
            _=>{}
        }
        Ok(self.is_being_dragged.get())
    }
    pub fn update_dragged_on_down(&self,view:&View,host:&dyn PagedViewHost,event:Event<'_>)
        ->Result<(),CallbackFailure>{
        let distance=self.scroller()?.final_x()?.wrapping_sub(self.scroller()?.current_x()?).wrapping_abs();
        let finished=self.scroller()?.is_finished()?||distance<self.page_slop.get()/3;
        if finished{
            self.is_being_dragged.set(false);
            if !self.scroller()?.is_finished()?&&!self.free_scroll.get(){
                self.set_current_page(view,host,self.next_page(),super::INVALID_PAGE)?;
                self.page_end_transition(view,host)?;
            }
            self.is_being_dragged.set(!self.edge(true,|e|e.is_finished())?||!self.edge(false,|e|e.is_finished())?);
        }else{self.is_being_dragged.set(true);}
        let axis = self.primary_axis.get();
        let cross = 1 - axis;
        let coordinates = [event.x(0)?, event.y(0)?];
        let bounds = view.bounds()?;
        let displacement = coordinates[cross] / bounds[cross + 2].wrapping_sub(bounds[cross]) as f32;
        if !self.edge(true,|e|e.is_finished())?{self.edge(true,|e|e.on_pull_distance(0.,1.-displacement))?;}
        if !self.edge(false,|e|e.is_finished())?{self.edge(false,|e|e.on_pull_distance(0.,displacement))?;}
        Ok(())
    }
    pub fn determine_scrolling_start(&self,view:&View,host:&dyn PagedViewHost,event:Event<'_>,scale:f32)
        ->Result<(),CallbackFailure>{
        let index=event.find_pointer_index(self.active_pointer_id.get())?;
        if index==-1{return Ok(());}
        let primary=self.gesture_primary(event,index)?;
        let difference=(primary-self.last_motion.get() as f32).abs() as i32;
        if difference>round(scale*self.touch_slop.get() as f32)||event.action()?==254{
            self.is_being_dragged.set(true);
            self.total_motion.set(self.total_motion.get()+(self.last_motion.get() as f32-primary).abs());
            self.last_motion.set(primary as i32);
            self.page_begin_transition(view,host)?;
            view.request_disallow_intercept_touch_event(true)?;
        }
        Ok(())
    }
    pub fn touch(&self,view:&View,host:&dyn PagedViewHost,event:Event<'_>)->Result<bool,CallbackFailure>{
        if view.child_count()?<=0{return Ok(false);}
        self.acquire_tracker(event)?;
        match event.action()?&255 {
            0=>{
                host.update_dragged_on_down(view,event)?;
                if !self.scroller()?.is_finished()?{self.abort_scroller_animation(view,host,false)?;}
                self.remember_down(event)?;
                if self.is_being_dragged.get(){self.page_begin_transition(view,host)?;}
            },
            254=>{host.determine_scrolling_start(view,event)?;self.allow_easy_fling.set(true);},
            2=>if self.is_being_dragged.get(){
                let index=event.find_pointer_index(self.active_pointer_id.get())?;
                if index==-1{return Ok(true);}
                let axis = self.primary_axis.get();
                let cross = 1 - axis;
                let scroll = view.scroll()?;
                let old_scroll = scroll[axis];
                let coordinates = [event.x(index)? as i32, event.y(index)? as i32];
                let primary = coordinates[axis];
                let mut delta = self.last_motion.get().wrapping_sub(primary);
                let bounds = view.bounds()?;
                let size = bounds[axis + 2].wrapping_sub(bounds[axis]) as f32;
                let cross_size = bounds[cross + 2].wrapping_sub(bounds[cross]);
                let displacement = if size == 0. || cross_size == 0 { 0. }
                    else { coordinates[cross] as f32 / cross_size as f32 };
                self.total_motion.set(self.total_motion.get()+delta.wrapping_abs() as f32);
                if self.allow_over_scroll.get(){
                    let consumed=if delta<0&&self.edge(false,|e|e.distance())?!=0.{
                        round(size*self.edge(false,|e|e.on_pull_distance(delta as f32/size,displacement))?)
                    }else if delta>0&&self.edge(true,|e|e.distance())?!=0.{
                        round(-size*self.edge(true,|e|e.on_pull_distance(-(delta as f32)/size,1.-displacement))?)
                    }else{0};
                    delta=delta.wrapping_sub(consumed);
                }
                delta=(delta as f32/self.primary_scale(view)?) as i32;self.last_motion.set(primary);
                if delta!=0{
                    self.scroll_primary_to(view, old_scroll.wrapping_add(delta), scroll[cross])?;
                    if self.allow_over_scroll.get(){
                        let pulled=old_scroll.wrapping_add(delta) as f32;
                        if pulled<(self.min_scroll.get() as f32){
                            self.edge(true,|e|e.on_pull_distance(-(delta as f32)/size,1.-displacement))?;
                            if !self.edge(false,|e|e.is_finished())?{self.edge(false,|e|e.on_release())?;}
                        }else if pulled>(self.max_scroll.get() as f32){
                            self.edge(false,|e|e.on_pull_distance(delta as f32/size,displacement))?;
                            if !self.edge(true,|e|e.is_finished())?{self.edge(true,|e|e.on_release())?;}
                        }
                        if !self.edge(true,|e|e.is_finished())?||!self.edge(false,|e|e.is_finished())?{view.post_invalidate_on_animation()?;}
                    }
                }else{view.awaken_scroll_bars()?;}
            }else{host.determine_scrolling_start(view,event)?;},
            1=>{
                if self.is_being_dragged.get(){
                    let index=event.find_pointer_index(self.active_pointer_id.get())?;
                    if index==-1{return Ok(true);}
                    let primary=self.gesture_primary(event,index)?;let tracker=self.tracker()?;
                    tracker.compute_current_velocity(1000,self.maximum_velocity.get() as f32)?;
                    let axis = self.primary_axis.get();
                    let pointer = self.active_pointer_id.get();
                    let velocity = if axis == 0 { tracker.x_velocity(pointer)? }
                        else { tracker.y_velocity(pointer)? } as i32;
                    let delta=primary-self.down_primary.get();
                    let Some(current)=view.child_at(self.current_page())? else{
                        native_log_output::error_nullable(native_log_output::MAIN,Some(&"PagedView".to_utf16_vec()),
                            Some(&"current page was null. this should not happen.".to_utf16_vec()))?;
                        return Ok(true);
                    };
                    let size=(current.view().measured_size()?[axis] as f32*self.primary_scale(view)?) as i32;
                    let significant=delta.abs()>size as f32*0.4;
                    self.total_motion.set(self.total_motion.get()+(self.last_motion.get() as f32-primary).abs());
                    let passed=self.allow_easy_fling.get()||self.total_motion.get()>self.page_slop.get() as f32;
                    let threshold=if self.allow_easy_fling.get(){self.easy_fling_threshold_velocity.get()}else{self.fling_threshold_velocity.get()} as f32;
                    let fling=passed&&velocity.wrapping_abs() as f32>threshold;
                    let delta_left=if self.is_rtl.get(){delta>0.}else{delta<0.};
                    let velocity_left=if self.is_rtl.get(){velocity>0}else{velocity<0};
                    if !self.free_scroll.get(){
                        let velocity_sign=if velocity==0{0.}else{(velocity as f32).signum()};
                        let delta_sign=if delta==0.{delta}else{delta.signum()};
                        let return_original=delta.abs()>size as f32*0.33&&velocity_sign!=delta_sign&&fling;
                        let page=self.current_page();
                        let action=if ((significant&&!delta_left&&!fling)||(fling&&!velocity_left))&&page>0{
                            ScrollAction::Velocity(if return_original{page}else{page.wrapping_sub(host.panel_count()?)},velocity)
                        }else if ((significant&&delta_left&&!fling)||(fling&&velocity_left))&&page<view.child_count()?.wrapping_sub(1){
                            ScrollAction::Velocity(if return_original{page}else{page.wrapping_add(host.panel_count()?)},velocity)
                        }else{ScrollAction::Destination};
                        host.defer_scroll_action(view,action)?;
                    }else{
                        if !self.scroller()?.is_finished()?{self.abort_scroller_animation(view,host,true)?;}
                        let initial=self.primary_scroll(view)?;let max=self.max_scroll.get();let min=self.min_scroll.get();
                        if (initial>=max&&(velocity_left||!fling))||(initial<=min&&(!velocity_left||!fling)){
                            self.scroller()?.spring_back(initial,0,[min,max,0,0])?;
                            self.next_page.set(self.destination_page(view,host,initial)?);
                        }else{
                            let bounds=view.bounds()?;
                            self.scroller()?.fling(initial,0,velocity.wrapping_neg(),0,[min,max,0,0],
                                [round(bounds[2].wrapping_sub(bounds[0]) as f32*0.5*0.07),0])?;
                            self.next_page.set(self.destination_page(view,host,self.scroller()?.final_x()?)?);
                            host.defer_scroll_action(view,ScrollAction::FreeScrollEnded)?;
                        }
                        view.invalidate()?;
                    }
                }
                self.edge(true,|e|e.on_release())?;self.edge(false,|e|e.on_release())?;self.reset_touch_state()?;
            },
            3=>{
                if self.is_being_dragged.get(){host.defer_scroll_action(view,ScrollAction::Destination)?;}
                self.edge(true,|e|e.on_release())?;self.edge(false,|e|e.on_release())?;self.reset_touch_state()?;
            },
            6=>{self.secondary_pointer_up(event)?;self.release_tracker()?;},
            _=>{}
        }
        Ok(true)
    }
}
