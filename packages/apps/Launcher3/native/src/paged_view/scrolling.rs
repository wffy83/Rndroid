// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PagedView scroll settlement and per-instance deferred commands.
use super::{PagedView,PagedViewHost,INVALID_PAGE};
use super::touch::round;
use native_handler_runtime::CallbackFailure;
use native_view_client::View;

/// The original private Runnable arguments; no command escapes this PagedView.
#[derive(Clone,Copy)]
pub enum ScrollAction { Destination, Velocity(i32,i32), FreeScrollEnded }
impl PagedView {
    pub(super) fn page_begin_transition(&self,view:&View,host:&dyn PagedViewHost)->Result<(),CallbackFailure>{
        if !self.is_page_in_transition.get(){self.is_page_in_transition.set(true);host.on_page_begin_transition(view)?;}
        Ok(())
    }
    pub(super) fn destination_page(&self,view:&View,host:&dyn PagedViewHost,scroll:i32)->Result<i32,CallbackFailure>{
        let axis = self.primary_axis.get();
        let pivot = if axis == 0 { view.pivot_x()? } else { view.pivot_y()? };
        let scale = self.primary_scale(view)?;
        let center=round(scroll as f32+(view.measured_size()?[axis] as f32/2.-pivot)/scale+pivot);
        let mut nearest=-1;let mut distance=i32::MAX;let count=view.child_count()?;
        for index in 0..count{
            let child=view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let [offset, size] = host.adjusted_page_bounds(view, index, &child, [
                child.view().bounds()?[axis], child.view().measured_size()?[axis],
            ])?;
            let current=offset.wrapping_add(size/2).wrapping_sub(center).wrapping_abs();
            if current<distance{distance=current;nearest=index;}
        }
        Ok(nearest)
    }
    pub fn run_scroll_action(&self,view:&View,host:&dyn PagedViewHost,action:ScrollAction)->Result<(),CallbackFailure>{
        match action{
            ScrollAction::Destination=>{self.snap_to_page(view,host,self.destination_page(view,host,self.primary_scroll(view)?)?,self.page_snap_animation_duration.get())?;},
            ScrollAction::Velocity(page,velocity)=>{self.snap_with_velocity(view,host,page,velocity)?;},
            ScrollAction::FreeScrollEnded=>host.on_not_snapping_in_free_scroll(view,self)?,
        }
        Ok(())
    }
    pub(crate) fn snap_to_page(&self,view:&View,host:&dyn PagedViewHost,page:i32,duration:i32)->Result<bool,CallbackFailure>{
        let page=self.validate_new_page(view,host,page)?;
        let delta=self.scroll_for_page(view,page)?.wrapping_sub(self.primary_scroll(view)?);
        self.snap_delta(view,host,page,delta,duration)
    }
    pub(crate) fn snap_to_page_with_default_duration(&self, view: &View,
        host: &dyn PagedViewHost, page: i32) -> Result<bool, CallbackFailure> {
        self.snap_to_page(view, host, page, self.page_snap_animation_duration.get())
    }
    fn snap_with_velocity(&self,view:&View,host:&dyn PagedViewHost,page:i32,velocity:i32)->Result<bool,CallbackFailure>{
        let page=self.validate_new_page(view,host,page)?;let half=view.measured_size()?[self.primary_axis.get()]/2;
        let delta=self.scroll_for_page(view,page)?.wrapping_sub(self.primary_scroll(view)?);
        if velocity.wrapping_abs()<self.min_fling_velocity.get(){
            return self.snap_to_page(view,host,page,self.page_snap_animation_duration.get());
        }
        let ratio=delta.wrapping_abs() as f32/half.wrapping_mul(2) as f32;
        let ratio=if ratio.is_nan(){ratio}else{ratio.min(1.)};
        let factor=f64::from(0.3f32)*std::f64::consts::PI/2.;
        let influence=f64::from(((ratio-0.5) as f64*factor) as f32).sin() as f32;
        let distance=half as f32+half as f32*influence;
        let velocity=velocity.wrapping_abs().max(self.min_snap_velocity.get());
        let duration=round(1000.*(distance/velocity as f32).abs()).wrapping_mul(4);
        self.snap_delta(view,host,page,delta,duration)
    }
    fn snap_delta(&self,view:&View,host:&dyn PagedViewHost,page:i32,delta:i32,mut duration:i32)->Result<bool,CallbackFailure>{
        if self.first_layout.get(){self.set_current_page(view,host,page,INVALID_PAGE)?;return Ok(false);}
        // This product selects src_build_config IS_STUDIO_BUILD=false. It does
        // not read WINDOW_ANIMATION_SCALE here (same as the original product).
        let page=self.validate_new_page(view,host,page)?;self.next_page.set(page);
        view.awaken_scroll_bars_after(duration)?;
        if duration==0{duration=delta.wrapping_abs();}
        if duration!=0{self.page_begin_transition(view,host)?;}
        if !self.scroller()?.is_finished()?{self.abort_scroller_animation(view,host,false)?;}
        self.scroller()?.start_scroll_duration(self.primary_scroll(view)?,0,delta,0,duration)?;
        self.notify_page_switch_listener()?;view.invalidate()?;
        Ok(delta.wrapping_abs()>0)
    }
    fn accessibility_enabled(view:&View)->Result<bool,CallbackFailure>{
        view.context()?.accessibility_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .is_enabled().map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    pub fn on_page_end_transition(&self,view:&View)->Result<(),CallbackFailure>{
        self.current_page_scroll_diff.set(0);
        if crate::utilities::Utilities::is_running_in_test_harness()?&&Self::accessibility_enabled(view)?{
            return Err(crate::boundary("PagedView enabled UI automation scroll-finished event is unpaired"));
        }
        if let Some(page)=view.child_at(self.current_page())?{
            if Self::accessibility_enabled(page.view())?{
                return Err(crate::boundary("PagedView enabled accessibility custom focused event is unpaired"));
            }
        }
        let callback=self.on_transition_end.borrow().clone();
        if let Some(callback)=callback{
            callback()?;
            let old=self.on_transition_end.take();drop(old);
        }
        Ok(())
    }
    pub fn compute_scroll(&self,view:&View,host:&dyn PagedViewHost)->Result<bool,CallbackFailure>{
        let scroller = self.scroller()?;
        if scroller.compute_scroll_offset()?{
            // OverScroller's X component carries the orientation's primary position.
            let old=self.primary_scroll(view)?;let new=scroller.current_x()?;
            if old!=new{self.scroll_primary_to(view,new,0)?;}
            if self.allow_over_scroll.get(){
                if new<self.min_scroll.get()&&old>=self.min_scroll.get(){
                    self.edge(true,|e|e.on_absorb(self.scroller()?.velocity()? as i32))?;
                    self.abort_scroller_animation(view,host,false)?;
                }else if new>self.max_scroll.get()&&old<=self.max_scroll.get(){
                    self.edge(false,|e|e.on_absorb(self.scroller()?.velocity()? as i32))?;
                    self.abort_scroller_animation(view,host,false)?;
                }
                // Workspace inherits the empty onEdgeAbsorbingScroll hook.
            }
            let final_position = [scroller.final_x()?, scroller.final_y()?][self.primary_axis.get()];
            if new==final_position&&self.edge(true,|e|e.is_finished())?&&self.edge(false,|e|e.is_finished())?{
                self.abort_scroller_animation(view,host,false)?;
            }
            view.invalidate()?;
            return Ok(true);
        }else if self.next_page.get()!=INVALID_PAGE{
            if Self::accessibility_enabled(view)?&&self.current_page()!=self.next_page(){
                return Err(crate::boundary("PagedView enabled accessibility scrolled event is unpaired"));
            }
            let previous=self.current_page();
            self.page_state.set_current_page(self.validate_new_page(view,host,self.next_page.get())?);
            self.current_scroll_over_page.set(self.current_page());self.next_page.set(INVALID_PAGE);
            host.notify_page_switch_listener(view,previous)?;
            if !self.is_being_dragged.get(){self.page_end_transition(view,host)?;}
            // Keep the subclass's original page-announcement gate (Workspace
            // suppresses it while moving into the overlay).
            if host.can_announce_page(view)?&&Self::accessibility_enabled(view)?{
                return Err(crate::boundary("PagedView enabled page announcement is unpaired"));
            }
        }
        Ok(false)
    }
}
