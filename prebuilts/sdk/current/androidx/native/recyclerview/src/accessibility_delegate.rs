// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RV/Item accessibility delegates. The original weak-key Map is a
//! CoreOj object which owns the strong values and retires them outside mutable
//! operations. APP code keeps no duplicate capture/value array.
use crate::view_holder::RootedHolder;
use native_androidx_core::accessibility_delegate_compat::{CompatClassFields,CompatReference};
use native_handler_runtime::CallbackFailure;
use native_view_client::{View,ViewResult};
use native_weak_hash_map_client::{WeakHashMap,IdentityWeakKey};
use std::rc::Rc;

// Core alone owns strong values and weak-key expunge. Retired values leave
// Core's mutable borrow before Drop; no shadow value/capture array is needed.
struct OriginalDelegates{map:WeakHashMap}
impl OriginalDelegates{
    fn new()->Result<Self,CallbackFailure>{Ok(Self{map:WeakHashMap::new()?})}
    fn key(view:&ViewResult)->Result<IdentityWeakKey,CallbackFailure>{
        let (weak, identity, is_alive) = view.weak_binding()?.into_liveness_binding();
        Ok(IdentityWeakKey { weak, identity, is_alive })
    }
    unsafe fn put(&self,view:&ViewResult,value:&CompatReference)->Result<(),CallbackFailure>{
        let key=Self::key(view)?;let reference=value.reference();
        // The sole Map preserves its installed-entry prefix if resize fails.
        self.map.put(&key,&reference).1.map(drop)
    }
    unsafe fn remove(&self,view:&ViewResult)->Result<Option<CompatReference>,CallbackFailure>{
        let key=Self::key(view)?;
        let value=self.map.remove(&key)?;
        value.as_ref().map(|value|CompatReference::acquire(value.as_reference())).transpose()
    }
}
struct Inner{parent:CompatReference,item:CompatReference,original:OriginalDelegates,
    manager:Option<native_accessibility_manager_client::AccessibilityManager>,statics:CompatClassFields}
#[derive(Clone)]
pub struct RecyclerAccessibility(Rc<Inner>);
impl RecyclerAccessibility{
    pub unsafe fn new(view:&ViewResult,manager:Option<native_accessibility_manager_client::AccessibilityManager>,
        statics:&CompatClassFields)->Result<Self,CallbackFailure>{
        let weak=view.weak_binding()?;
        // AccessibilityDelegateCompat super first; getItemDelegate observes
        // the original not-yet-assigned null, then constructs ItemDelegate.
        let parent=CompatReference::new(statics,Some(&weak))?;
        let item=CompatReference::new(statics,Some(&weak))?;
        let original=OriginalDelegates::new()?;
        item.set_recycler_delegate(&parent);parent.set_item(item.clone())?;
        Ok(Self(Rc::new(Inner{parent,item,original,manager,statics:statics.clone()})))
    }
    pub unsafe fn install(&self,view:&View)->Result<(),CallbackFailure>{
        CompatReference::set(view,Some(&self.0.parent),&self.0.statics)
    }
    pub fn is_enabled(&self)->Result<bool,CallbackFailure>{
        self.0.manager.as_ref().map(|manager|manager.is_enabled().map_err(native_binder_failure_sdk::status_to_callback_failure))
            .transpose().map(|value|value.unwrap_or(false))
    }
    pub unsafe fn attach_on_bind(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{
        if !self.is_enabled()?{return Ok(());}
        let view=holder.item_view.view();if view.important_for_accessibility()?==0{view.set_important_for_accessibility(1)?;}
        let delegate=CompatReference::get(view)?;
        if let Some(delegate)=delegate{if !delegate.same_instance(&self.0.item){self.0.original.put(&holder.item_view,&delegate)?;}}
        CompatReference::set(view,Some(&self.0.item),&self.0.statics)
    }
    pub unsafe fn restore(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{
        let original=self.0.original.remove(&holder.item_view)?;
        CompatReference::set(holder.item_view.view(),original.as_ref(),&self.0.statics)
    }
}
