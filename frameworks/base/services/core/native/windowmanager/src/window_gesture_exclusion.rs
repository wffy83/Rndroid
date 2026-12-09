// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WindowState operands and accounting used by gesture exclusion.
//! Geometry remains in the shared HWUI Region owner, not a gesture engine.
use super::*;
impl WindowState{
    pub(in crate::window_manager) fn gesture_exclusion_local(&self,touchable:&Region,local:&mut Region)->Result<(),CallbackFailure>{
        let sticky=self.attributes.insets_flags.behavior.load(Ordering::Relaxed)==2
            && self.requested_visible_types.load(Ordering::Relaxed)&2==0;
        let implicit=if sticky&&self.service_for_surface()?.gestures_excluded_by_pre_q_sticky_immersive(){
            self.activity_record()?.map_or(false,|activity|activity.target_sdk_for_gesture_exclusion()<29)
        }else{false};
        if implicit{local.set(touchable);}else{
            local.set_empty();
            let count=self.fields.lock()
                .as_ref().expect("original WindowState fields").exclusion_rects.as_slice().len();
            for index in 0..count{
                let rectangle=self.fields.lock()
                    .as_ref().expect("original WindowState fields").exclusion_rects.as_slice().get(index).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let rectangle=*rectangle.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                local.op_rect(rectangle.left,rectangle.top,rectangle.right,rectangle.bottom,2);
            }
            local.scale(f32::from_bits(self.global_scale.load(Ordering::Relaxed)));
            let frame=self.frame_for_policy();local.translate(frame.left,frame.top);
            local.op_region(touchable,1);
        }Ok(())
    }
    pub(in crate::window_manager) fn gesture_exclusion_restrictions(&self,ignore_request:bool)->bool{
        self.needs_gesture_exclusion_restrictions(ignore_request)
    }
    pub(in crate::window_manager) fn set_last_exclusion_heights(&self,side:usize,requested:i32,granted:i32)
        ->Result<(),CallbackFailure>{
        let (changed,shown)={let fields=self.fields.lock();
            let fields=fields.as_ref().expect("original WindowState fields");
            (fields.last_granted_exclusion_height[side]!=granted
                ||fields.last_requested_exclusion_height[side]!=requested,
                fields.last_shown_changed_reported)};
        if changed{
            if shown{self.log_exclusion_restrictions(side)?;}
            let mut fields=self.fields.lock();
            let fields=fields.as_mut().expect("original WindowState fields");
            fields.last_granted_exclusion_height[side]=granted;
            fields.last_requested_exclusion_height[side]=requested;
        }Ok(())
    }
}
