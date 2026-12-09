// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original View selection/clip setters used by the first AllApps layout.
use super::*;
impl View{
    /// Original setActivated, including invalidate and the concrete drawable state.
    ///
    /// # Safety
    /// Same original serialized View owner with the selected complete receiver.
    pub(super) unsafe fn set_activated_super(&self, receiver: &dyn ViewObject, activated: bool)
        -> Result<(), CallbackFailure> {
        const ACTIVATED: i32 = 0x4000_0000;
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if (fields.private_flags & ACTIVATED != 0) == activated { return Ok(()); }
            if activated { fields.private_flags |= ACTIVATED; }
            else { fields.private_flags &= !ACTIVATED; }
        }
        self.invalidate()?;
        receiver.refresh_drawable_state()?;
        if let Some(group) = receiver.inherited_group() {
            let (children, count) = group.rooted_child_array()?;
            for index in 0..count {
                children.with_child(index, |child| child.set_activated(activated))?;
            }
        }
        Ok(())
    }
    /// Same mPrivateFlags transition, original reset/invalidations and callback
    /// order. No accessibility or drawable operation executes under fields.
    /// # Safety
    /// Same original concrete receiver, hierarchy owner and complete source.
    #[inline(always)]
    pub unsafe fn set_selected_super<O:ViewObject+?Sized>(&self,receiver:&O,selected:bool)
        ->Result<(),CallbackFailure>{
        self.set_selected_super_shared(receiver.as_view_object(), selected)
    }
    #[inline(never)]
    unsafe fn set_selected_super_shared(&self,receiver: &dyn ViewObject,selected:bool)
        ->Result<(),CallbackFailure>{
        {
            let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if (fields.private_flags&4!=0)==selected{return Ok(());}
            fields.private_flags=(fields.private_flags&!4)|if selected{4}else{0};
        }
        if !selected{self.reset_pressed_state(receiver)?;}
        self.invalidate()?;
        receiver.refresh_drawable_state()?;
        receiver.dispatch_set_selected(selected)?;
        if selected{receiver.send_accessibility_event(4)}else{self.notify_accessibility_state_changed(0)}
    }
    /// Same original mClipBounds copy and RenderNode staging clip assignment.
    /// # Safety
    /// Same serialized hierarchy/node owner, with no concurrent Rect mutation.
    pub unsafe fn set_clip_bounds(&self,bounds:Option<crate::native_rect::Rect>)->Result<(),CallbackFailure>{
        let node={
            let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.clip_bounds==bounds{return Ok(());}
            fields.clip_bounds=bounds;
            fields.render_node.clone()
        }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        node.set_clip_rect(bounds);
        self.invalidate_view_property(false,false)
    }
}
impl ViewGroup{
    pub(super) unsafe fn dispatch_set_selected_super(&self,selected:bool)->Result<(),CallbackFailure>{
        let (children,count)=self.rooted_child_array()?;
        for index in 0..count{children.with_child(index,|child|child.set_selected(selected))?;}
        Ok(())
    }
}
