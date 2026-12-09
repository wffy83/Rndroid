// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original enabled-state/cancel prefix and ViewGroup captured-array walk.
use super::*;
impl View{
    /// # Safety
    /// Same complete View/Context and serialized original hierarchy owner.
    /// read names this actual View from its accepted API/current native ctor
    /// source; keep that source/code through the original callbacks.
    pub unsafe fn set_enabled_super(&self,enabled:bool,read:&ViewReadLoan<'_>)->Result<(),CallbackFailure>{
        if enabled==self.is_enabled(){return Ok(());}
        self.set_flags_in_read(if enabled{0}else{0x20},0x20,read)?;
        let receiver=read.rooted()?;
        let allocation=receiver.allocation()?;
        allocation.refresh_drawable_state()?;
        self.invalidate_detached(true,true)?;
        if !enabled{allocation.dispatch_cancel_pending_input_events()?;}
        self.notify_accessibility_state_changed(1<<12)
    }
    /// Original cancelPendingInputEvents order over the same cached callbacks.
    pub(crate) unsafe fn cancel_pending_input_super(&self)->Result<(),CallbackFailure>{
        self.reference()?.with_read(|read| {
            self.remove_click_callback_in_read(read)?;
            self.remove_long_press_callback_in_read(read)?;
            self.remove_tap_callback_in_read(read)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3|=0x10;
            Ok(())
        })
    }

}
impl ViewGroup{
    pub(super) unsafe fn cancel_pending_input_children(&self)->Result<(),CallbackFailure>{
        let(children,count)=self.rooted_child_array()?;
        for index in 0..count{children.with_child(index,|child|child.dispatch_cancel_pending_input_events())?;}
        Ok(())
    }
}
