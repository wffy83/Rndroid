// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Workspace's actual PagedView overrides, pinned-child geometry and wallpaper tap.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_motion_event_client::BorrowedMotionEvent as Event;
impl Workspace{
    fn trackpad_multi_finger(&self,event:Event<'_>)->Result<bool,CallbackFailure>{
        Ok(crate::config::feature_flags::FeatureFlags::enable_trackpad_gesture(self.activity()?.application_context())?
            &&event.classification()?==4)
    }
    pub(crate) fn intercept_touch(&self,view:&View,event:Event<'_>)->Result<bool,CallbackFailure>{
        if self.trackpad_multi_finger(event)?{return Ok(false);}
        self.paged.intercept_touch(view,self,event)
    }
    pub(crate) fn touch(&self,view:&View,event:Event<'_>)->Result<bool,CallbackFailure>{
        if self.trackpad_multi_finger(event)?{return Ok(false);}
        self.paged.touch(view,self,event)
    }
    pub(super) fn update_touch_down(&self,view:&View,event:Event<'_>)->Result<(),CallbackFailure>{
        self.paged.update_dragged_on_down(view,self,event)?;
        self.touch_down.set([event.x(0)?,event.y(0)?]);
        let pinned=self.first_page_pinned_item.borrow().clone();
        if let Some(pinned)=pinned{
            let mut point=self.touch_down.get();
            let child = pinned.rooted()?;
            let source=self.original_view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .result_in_source(view)?;
            crate::utilities::Utilities::map_coord_in_self_to_descendant(&child,&source,&mut point)?;
            // Preserve the original independent field/getter reads after mapping.
            let pinned=self.first_page_pinned_item.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let child = pinned.rooted()?;
            self.event_over_pinned.set(child.view().bounds()?[0] as f32<=point[0]
                &&child.view().bounds()?[2] as f32>=point[0]
                &&child.view().bounds()?[1] as f32<=point[1]
                &&child.view().bounds()?[3] as f32>=point[1]);
        }else{self.event_over_pinned.set(false);}
        Ok(())
    }
    pub(super) fn determine_touch_scroll(&self,view:&View,event:Event<'_>)->Result<(),CallbackFailure>{
        // Preserve !(progress > 0.5), including its true result for NaN.
        if (self.is_switching_state.get()&&self.transition_progress.get().partial_cmp(&0.5)!=Some(std::cmp::Ordering::Greater))||self.event_over_pinned.get(){return Ok(());}
        let down=self.touch_down.get();let dx=(event.x(0)?-down[0]).abs();let dy=(event.y(0)?-down[1]).abs();
        if dx==0.{return Ok(());}
        let mut theta=((dy/dx) as f64).atan() as f32;
        if dx>self.paged.touch_slop() as f32||dy>self.paged.touch_slop() as f32{
            self.paged.cancel_current_page_long_press(view,self)?;
        }
        let max=std::f32::consts::PI/3.;let start=std::f32::consts::PI/6.;
        if theta>max{return Ok(());}
        let scale=if theta>start{
            theta-=start;1.+4.*((theta/(max-start)) as f64).sqrt() as f32
        }else{1.};
        self.paged.determine_scrolling_start(view,self,event,scale)
    }
    pub(crate) fn wallpaper_tap(&self,view:&View,event:Event<'_>)->Result<(),CallbackFailure>{
        let mut position=self.temp_xy.get();view.location_on_screen(Some(&mut position))?;self.temp_xy.set(position);
        let index=event.action_index()?;
        position[0]=position[0].wrapping_add(event.x(index)? as i32);self.temp_xy.set(position);
        position[1]=position[1].wrapping_add(event.y(index)? as i32);self.temp_xy.set(position);
        let binding = self.wallpaper_manager.borrow().clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager = binding.rooted()?;
        let token=view.window_token()?;
        let action=if event.action()?==1{"android.wallpaper.tap"}else{"android.wallpaper.secondaryTap"};
        manager.send_wallpaper_command(token.as_ref(),Some(&action.to_utf16_vec()),position[0],position[1],0,None)
    }
}
