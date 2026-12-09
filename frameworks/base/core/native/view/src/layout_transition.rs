// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/animation/LayoutTransition.java
// Copyright (C) 2010 The Android Open Source Project

//! ViewGroup's LayoutTransition field and its hierarchy listener.
use crate::native_layout_transition::LayoutTransition;
use crate::native_view::{View,ViewReference};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc,Weak};

/// Original TransitionListener callback as used by ViewGroup's own listener.
pub(crate) trait LayoutTransitionListener:Send+Sync {
    /// Original start callback.
    /// # Safety
    /// Actual serialized hierarchy and parent/child/source through return.
    unsafe fn start_transition(&self,parent:&ViewReference,child:&ViewReference,kind:i32)->Result<(),CallbackFailure>;
    /// Original end callback.
    /// # Safety
    /// Same hierarchy/thread and complete receivers through release return.
    unsafe fn end_transition(&self,transition:&LayoutTransition,parent:&ViewReference,child:&ViewReference,kind:i32)->Result<(),CallbackFailure>;
}

pub(super) struct GroupListener{pub(super) parent:Weak<View>}
impl LayoutTransitionListener for GroupListener {
    unsafe fn start_transition(&self,_parent:&ViewReference,child:&ViewReference,kind:i32)->Result<(),CallbackFailure>{
        if kind==3{
            let view=self.parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if child.view().parent()?.as_ref().map_or(false,|parent|
                parent.source_allocation_identity()==Arc::as_ptr(&view)as usize){
                return Err(crate::native_view::construction::unpaired("ViewGroup active disappearing startViewTransition"));}
        }Ok(())
    }
    unsafe fn end_transition(&self,transition:&LayoutTransition,_parent:&ViewReference,_child:&ViewReference,kind:i32)
        ->Result<(),CallbackFailure>{
        let view=self.parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let reference=view.reference()?;let allocation=reference.allocation()?;
        let group=allocation.inherited_group().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let suppressed=group.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).layout_called_while_suppressed;
        if suppressed&&!transition.is_changing_layout(){view.request_layout()?;
            group.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).layout_called_while_suppressed=false;}
        if kind==3&&group.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).transitioning_views.is_some(){
            return Err(crate::native_view::construction::unpaired("ViewGroup active disappearing endViewTransition"));}Ok(())
    }
}
impl crate::native_view::ViewGroup {
    /// Original getLayoutTransition field, retaining the SAME concrete owner.
    pub(crate) fn layout_transition(&self)->Option<Arc<LayoutTransition>>{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).transition.clone()
    }
    /// Original previous cancel/remove → field assignment → new add sequence.
    /// The old value is released outside the field lock.
    pub(crate) fn set_layout_transition(&self,value:Option<Arc<LayoutTransition>>)->Result<(),CallbackFailure>{
        let listener=Some(self.transition_listener.clone());
        if let Some(previous)=self.layout_transition(){previous.cancel()?;previous.remove_listener(&listener)?;}
        let old=std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .transition,value.clone());
        drop(old);
        if let Some(value)=value{value.add_listener(listener)?;}Ok(())
    }
}
