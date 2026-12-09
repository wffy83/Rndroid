// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View offsets: invalidate old area, publish both int fields, offset
//! the same RenderNode, then original parent/accessibility invalidation.
use super::*;
impl View{
    /// # Safety
    /// Same actual hierarchy/RenderNode owner through invalidation callbacks.
    pub unsafe fn offset_top_and_bottom(&self,offset:i32)->Result<(),CallbackFailure>{
        if offset==0{return Ok(());}
        let identity=self.constructor_render_node()?.has_identity_matrix();
        if identity{
            if self.is_hardware_accelerated(){self.invalidate_view_property(false,false)?;}
            else if let Some(parent)=self.parent()?{
                if let Some(attach)=self.attach_info(){
                    let r=attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tmp_inval_rect.clone();
                    let b=self.bounds();let (top,bottom,y)=if offset<0{(b[1].wrapping_add(offset),b[3],offset)}
                        else{(b[1],b[3].wrapping_add(offset),0)};
                    *r.lock().unwrap_or_else(std::sync::PoisonError::into_inner)=crate::native_rect::Rect{
                        left:0,top:y,right:b[2].wrapping_sub(b[0]),bottom:bottom.wrapping_sub(top)};
                    self.with_physical_receiver(|child| parent.invalidate_child(child,&r))?;
                }
            }
        }else{self.invalidate_view_property(false,false)?;}
        {let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.bounds[1]=fields.bounds[1].wrapping_add(offset);fields.bounds[3]=fields.bounds[3].wrapping_add(offset);}
        self.constructor_render_node()?.offset_top_and_bottom(offset);
        if self.is_hardware_accelerated(){
            self.invalidate_view_property(false,false)?;self.invalidate_parent_if_quick_rejected()?;
        }else{
            if !identity{self.invalidate_view_property(false,true)?;}
            self.invalidate_parent_if_needed_for_offset()?;
        }
        self.notify_subtree_accessibility_state_changed()
    }
    /// # Safety
    /// Same actual hierarchy/RenderNode owner through invalidation callbacks.
    pub unsafe fn offset_left_and_right(&self,offset:i32)->Result<(),CallbackFailure>{
        if offset==0{return Ok(());}
        let identity=self.constructor_render_node()?.has_identity_matrix();
        if identity{
            if self.is_hardware_accelerated(){self.invalidate_view_property(false,false)?;}
            else if let Some(parent)=self.parent()?{
                if let Some(attach)=self.attach_info(){
                    let r=attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tmp_inval_rect.clone();
                    let b=self.bounds();let (left,right)=if offset<0{(b[0].wrapping_add(offset),b[2])}
                        else{(b[0],b[2].wrapping_add(offset))};
                    *r.lock().unwrap_or_else(std::sync::PoisonError::into_inner)=crate::native_rect::Rect{
                        left:0,top:0,right:right.wrapping_sub(left),bottom:b[3].wrapping_sub(b[1])};
                    self.with_physical_receiver(|child| parent.invalidate_child(child,&r))?;
                }
            }
        }else{self.invalidate_view_property(false,false)?;}
        {let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.bounds[0]=fields.bounds[0].wrapping_add(offset);fields.bounds[2]=fields.bounds[2].wrapping_add(offset);}
        self.constructor_render_node()?.offset_left_and_right(offset);
        if self.is_hardware_accelerated(){
            self.invalidate_view_property(false,false)?;self.invalidate_parent_if_quick_rejected()?;
        }else{
            if !identity{self.invalidate_view_property(false,true)?;}
            self.invalidate_parent_if_needed_for_offset()?;
        }
        self.notify_subtree_accessibility_state_changed()
    }
    fn invalidate_parent_if_needed_for_offset(&self)->Result<(),CallbackFailure>{
        if self.is_hardware_accelerated(){
            if let Some(parent)=self.parent()?.and_then(|parent|parent.inherited_group()){
                parent.view().invalidate()?;
            }
        }Ok(())
    }
}
