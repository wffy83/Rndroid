// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View Drawable.Callback schedule/remove, on its actual Root or detached queue.
use super::*;
use crate::native_graphics_drawable::ContainerAnimationRunnable;
struct DrawableAction(Arc<ContainerAnimationRunnable>);
impl QueuedViewAction for DrawableAction{
    fn snapshot_root(&self)->Result<Option<QueuedActionRoot>,CallbackFailure>{
        let root=self.0.source_root()?;
        Ok(Some(QueuedActionRoot::new(Arc::new(self.0.clone()),Some(root))))
    }

    fn callback_token(&self)->native_handler_runtime::CallbackToken{self.0.callback_token()}
    fn callback_class_name(&self)->Option<Vec<u16>>{Some(self.0.class_name_utf16().to_vec())}

    fn choreographer_callback(&self)->Option<&crate::native_choreographer::RunnableCallback>{Some(self.0.choreographer_callback())}

    unsafe fn run(&self)->Result<(),CallbackFailure>{self.0.run()}
}
impl View{
    pub(super) unsafe fn verify_drawable_class(&self,who:*const c_void)->Result<bool,CallbackFailure>{
        if let Some(result)=self.application_class().and_then(|class|class.verify_drawable(&self.inherited_view(),who)){result}
        else{Ok(self.verify_drawable(who))}
    }
    unsafe fn verify_drawable_allocation(&self,who:*const c_void)->Result<bool,CallbackFailure>{
        let allocation=self.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match allocation{
            Some(allocation)=>allocation.upgrade().ok_or_else(||CallbackFailure::new(ReleasedViewAllocation))?.verify_drawable(who),
            None=>self.verify_drawable_class(who),
        }
    }
    /// Original View.scheduleDrawable for the same actual Runnable and Drawable.
    /// # Safety
    /// Same UI owner and complete actual Drawable/View/code roots through RETURN.
    pub unsafe fn schedule_drawable(&self,who:*const c_void,task:Arc<ContainerAnimationRunnable>,when:i64,read:&ViewReadLoan<'_>)->Result<(),CallbackFailure>{
        if !self.verify_drawable_allocation(who)?{return Ok(());}
        let delay=when.wrapping_sub(native_handler_runtime::uptime_millis()as i64);
        if let Some(info)=self.attach_info(){
            let root=info.view_root.rooted().ok_or_else(||construction::unpaired("attached View lost original Root"))?.into_owned()?;
            let drawable=crate::native_graphics_drawable::borrow_instance(who).source_lease();
            let runnable=native_application_abi::SourceLease::Rust(Arc::new((task.clone(),task.source_root()?)));
            root.choreographer().post_callback_with_object_token(1,task.choreographer_callback(),who,&drawable,
                crate::native_choreographer::subtract_frame_delay(delay),&runnable)
        }else{
            let queue=self.queue_in_read(read)?;
            queue.post_delayed(Some(Arc::new(DrawableAction(task))),delay)
        }
    }
    /// Original View.unscheduleDrawable(who,what), including detached run-queue removal.
    /// # Safety
    /// Same live UI hierarchy/Drawable/Runnable through cancellation and release RETURN.
    pub unsafe fn unschedule_drawable(&self,who:*const c_void,task:Arc<ContainerAnimationRunnable>,read:&ViewReadLoan<'_>)->Result<(),CallbackFailure>{
        if !self.verify_drawable_allocation(who)?{return Ok(());}
        if let Some(info)=self.attach_info(){
            let root=info.view_root.rooted().ok_or_else(||construction::unpaired("attached View lost original Root"))?.into_owned()?;
            root.choreographer().remove_callbacks_for_object_token(1,Some(task.choreographer_callback()),who)?;
        }
        let queue=self.queue_in_read(read)?;let action=DrawableAction(task);
        queue.remove_callbacks(Some(&action))
    }
}
