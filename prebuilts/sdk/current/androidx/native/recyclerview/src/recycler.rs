// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RecyclerView.Recycler's scrap/cache/pool path. Each entry retains the
//! original Holder and View member, including aliases held by LayoutParams.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{adapter::{self,Adapter},holder_list::HolderList,layout_manager::LayoutManagerObject,
    layout_params::{self,Params},recycled_view_pool::RecycledViewPool,
    view_holder::{RootedHolder,ViewHolder,FLAG_BOUND,FLAG_UPDATE,FLAG_INVALID,FLAG_REMOVED,
        FLAG_RETURNED_FROM_SCRAP,FLAG_IGNORE,FLAG_TMP_DETACHED,FLAG_NOT_RECYCLABLE,
        FLAG_ADAPTER_POSITION_UNKNOWN}};
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewResult,ViewWeak};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak}};

/// These are the original inner Recycler's calls to its enclosing RV, not a
/// separate Android service/registry or an alternate View implementation.
pub(crate) trait Host {
    /// Read the original Adapter field under the enclosing RV operation.
    fn adapter(&self) -> Option<Rc<dyn Adapter>>;
    fn adapter_has_stable_ids(&self)->Option<bool>;
    fn item_count(&self)->i32;
    fn in_pre_layout(&self)->bool;
    fn layout_manager(&self)->Option<LayoutManagerObject>;
    fn original_view(&self) -> Result<ViewResult, CallbackFailure>;
    /// Project the accepted receiver for this RecyclerView.
    fn original_view_in_source(&self, source: &native_view_client::View) -> Result<ViewResult, CallbackFailure>;
    unsafe fn offset_position(&self,position:i32)->Result<i32,CallbackFailure>;
    unsafe fn hidden_non_removed_holder(&self,position:i32)->Result<Option<RootedHolder>,CallbackFailure>;
    unsafe fn attach_temporary_for_bind(&self,holder:&RootedHolder)->Result<(),CallbackFailure>;
    unsafe fn detach_temporary_after_bind(&self,holder:&RootedHolder)->Result<(),CallbackFailure>;
    unsafe fn remove_detached_holder(&self,holder:&RootedHolder)->Result<(),CallbackFailure>;
    /// Original removal under the same enclosing receiver's existing Full.
    /// # Safety
    /// source belongs to this actual RV and remains held through removal/CF/RETURN.
    unsafe fn remove_detached_holder_in_source(&self,holder:&RootedHolder,source:&native_view_client::View)->Result<(),CallbackFailure>;
    unsafe fn attach_accessibility_delegate_on_bind(&self,holder:&RootedHolder)->Result<(),CallbackFailure>;
    unsafe fn restore_accessibility_delegate(&self,holder:&RootedHolder)->Result<(),CallbackFailure>;
    unsafe fn dispatch_view_recycled(&self,holder:&RootedHolder)->Result<(),CallbackFailure>;
    fn remove_info_record(&self,holder:&Rc<ViewHolder>)->Result<(),CallbackFailure>;
    fn clear_prefetch_positions(&self);
    fn last_prefetch_included(&self,position:i32)->bool;
    unsafe fn exception_label(&self)->Result<Vec<u16>,CallbackFailure>;
}
pub struct Recycler {
    attached_scrap:HolderList, changed_scrap:RefCell<Option<HolderList>>, cached_views:HolderList,
    requested_cache_max:Cell<i32>,view_cache_max:Cell<i32>,pool:RefCell<Option<Rc<RecycledViewPool>>>,
    host:RefCell<Option<Weak<dyn Host>>>,
}
impl Recycler {
    pub(crate) fn new() -> Rc<Self> {
        let attached_scrap=HolderList::new();
        // mChangedScrap is originally null; its lazy positive animation writer
        // is not selected while the real AllApps item animator is null.
        let cached_views=HolderList::new();
        Rc::new(Self{attached_scrap,changed_scrap:RefCell::new(None),cached_views,
            requested_cache_max:Cell::new(2),view_cache_max:Cell::new(2),pool:RefCell::new(None),
            host:RefCell::new(None)})
    }
    pub(crate) fn bind_host(&self,host:Weak<dyn Host>){assert!(self.host.borrow().is_none());*self.host.borrow_mut()=Some(host);}
    fn host(&self)->Result<Rc<dyn Host>,CallbackFailure>{self.host.borrow().as_ref().and_then(Weak::upgrade)
        .ok_or_else(||boundary("same enclosing RecyclerView is required"))}
    pub fn cache_max(&self)->i32{self.view_cache_max.get()}
    pub fn scrap_count(&self)->i32{self.attached_scrap.size()}
    pub fn scrap_at(&self,index:i32)->Result<RootedHolder,CallbackFailure>{self.attached_scrap.get(index)}
    fn pool_field(&self)->Option<Rc<RecycledViewPool>>{self.pool.borrow().clone()}
    pub unsafe fn scrap_view(self:&Rc<Self>,holder:&RootedHolder)->Result<(),CallbackFailure>{
        let stable=self.host()?.adapter_has_stable_ids().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.scrap_with_host(holder,stable,||self.host()?.exception_label())
    }
    unsafe fn scrap_with_host(self:&Rc<Self>,holder:&RootedHolder,stable:bool,label:impl FnOnce()->Result<Vec<u16>,CallbackFailure>)->Result<(),CallbackFailure>{
        // canReuseUpdatedViewHolder is true for the real selected null animator.
        if holder.holder.has_any_flags(FLAG_INVALID)&&!holder.holder.has_any_flags(FLAG_REMOVED)&&!stable{
            let mut text="Called scrap view with an invalid view. Invalid views cannot be reused from scrap, they should rebound from recycler pool."
                .to_utf16_vec();text.extend(label()?);
            return Err(native_throwable_sdk::illegal_argument_message(Some(&text)));}
        holder.holder.set_scrap_container(Some(Rc::downgrade(self)),false);
        self.attached_scrap.add(holder)
    }
    pub unsafe fn unscrap(&self,holder:&Rc<ViewHolder>)->Result<(),CallbackFailure>{
        if holder.in_change_scrap.get(){return Err(boundary("positive changed scrap is not selected by the null item animator"));}
        let index=self.attached_scrap.index_of(holder);
        if index!=-1{let old=self.attached_scrap.remove(index)?;drop(old);}
        holder.set_scrap_container(None,false);holder.set_flags(0,FLAG_RETURNED_FROM_SCRAP);Ok(())
    }
    pub unsafe fn clear_scrap(&self)->Result<(),CallbackFailure>{
        self.attached_scrap.clear();if let Some(changed)=self.changed_scrap.borrow().as_ref(){changed.clear();}Ok(())
    }
    pub unsafe fn clear_changed_scrap(&self)->Result<(),CallbackFailure>{
        if let Some(changed)=self.changed_scrap.borrow().as_ref(){changed.clear();}Ok(())
    }
    pub unsafe fn clear_old_positions(&self)->Result<(),CallbackFailure>{
        for index in 0..self.cached_views.size(){self.cached_views.get(index)?.holder.clear_old_position();}
        for index in 0..self.attached_scrap.size(){self.attached_scrap.get(index)?.holder.clear_old_position();}
        if let Some(changed)=self.changed_scrap.borrow().as_ref(){for index in 0..changed.size(){changed.get(index)?.holder.clear_old_position();}}
        Ok(())
    }
    pub unsafe fn mark_item_decor_insets_dirty(&self)->Result<(),CallbackFailure>{
        for index in 0..self.cached_views.size(){let holder=self.cached_views.get(index)?;
            if let Some(params)=holder.item_view.view().layout_params()?{layout_params::with_params(&params,|params|{params.insets_dirty.set(true);Ok(())})?;}}
        Ok(())
    }
    pub unsafe fn offset_position_records_for_move(&self,from:i32,to:i32)->Result<(),CallbackFailure>{
        let(start,end,between)=if from<to{(from,to,-1)}else{(to,from,1)};
        for index in 0..self.cached_views.size(){let holder=self.cached_views.get(index)?;let position=holder.holder.position.get();
            if position<start||position>end{continue;}
            holder.holder.offset_position(if position==from{to.wrapping_sub(from)}else{between},false)?;}
        Ok(())
    }
    pub unsafe fn offset_position_records_for_insert(&self,start:i32,count:i32)->Result<(),CallbackFailure>{
        for index in 0..self.cached_views.size(){let holder=self.cached_views.get(index)?;
            if holder.holder.position.get()>=start{holder.holder.offset_position(count,false)?;}}Ok(())
    }
}
fn boundary(message:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,message))}

// Only this synchronous operation borrows the existing complete receiver. No
// source, Host facade or functional pair is written into Recycler's fields.
pub(super) struct RecyclerSource<'a>{pub(super) owner:&'a Rc<Recycler>,pub(super) source:&'a native_view_client::View<'a>}
impl std::ops::Deref for RecyclerSource<'_>{
    type Target=Recycler;
    fn deref(&self)->&Recycler{self.owner}
}
struct HostSource<'a>{owner:Rc<dyn Host>,source:&'a native_view_client::View<'a>}
impl std::ops::Deref for HostSource<'_>{
    type Target=dyn Host;
    fn deref(&self)->&(dyn Host+'static){self.owner.as_ref()}
}
impl HostSource<'_>{
    fn original_view(&self) -> Result<ViewResult, CallbackFailure> { self.owner.original_view_in_source(self.source) }
    unsafe fn remove_detached_holder(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{self.owner.remove_detached_holder_in_source(holder,self.source)}
    unsafe fn attach_temporary_for_bind(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{attach_temporary(holder,||self.original_view())}
    unsafe fn detach_temporary_after_bind(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{detach_temporary(holder,||self.original_view())}
}
pub(super) unsafe fn attach_temporary(holder:&RootedHolder,mut receiver:impl FnMut()->Result<ViewResult,CallbackFailure>)->Result<(),CallbackFailure>{
    let params=crate::layout_manager::view_params(&holder.item_view)?;
    receiver()?.view().attach_view_to_parent(holder.item_view.view(),receiver()?.view().child_count()?,&params)
}
pub(super) unsafe fn detach_temporary(holder:&RootedHolder,receiver:impl FnOnce()->Result<ViewResult,CallbackFailure>)->Result<(),CallbackFailure>{
    let view=receiver()?;let index=view.view().index_of_child(holder.item_view.view())?;view.view().detach_view_from_parent(index)
}
impl RecyclerSource<'_>{
    fn host(&self)->Result<HostSource<'_>,CallbackFailure>{Ok(HostSource{owner:self.owner.host()?,source:self.source})}
    pub(super) unsafe fn scrap_view(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{
        let stable=self.host()?.adapter_has_stable_ids().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.owner.scrap_with_host(holder,stable,||self.host()?.exception_label())
    }
}
macro_rules! receiver_recycler_methods{($receiver:ty)=>{impl $receiver{
    /// The original shared pool, including lazy creation and attach notification.
    pub(super) fn pool(&self) -> Result<Rc<RecycledViewPool>, CallbackFailure> {
        if let Some(pool) = self.pool_field() {
            return Ok(pool);
        }
        let pool = RecycledViewPool::new()?;
        drop(self.pool.replace(Some(pool.clone())));
        self.maybe_send_pooling_container_attach()?;
        Ok(pool)
    }
    pub unsafe fn update_view_cache_size(&self)->Result<(),CallbackFailure>{
        let extra=self.host()?.layout_manager().map_or(0,|layout|layout.value.fields().prefetch_max_count_observed.get());
        self.view_cache_max.set(self.requested_cache_max.get().wrapping_add(extra));
        let mut index=self.cached_views.size().wrapping_sub(1);
        while index>=0&&self.cached_views.size()>self.view_cache_max.get(){self.recycle_cached_view_at(index)?;index-=1;}Ok(())
    }
    pub unsafe fn clear(&self)->Result<(),CallbackFailure>{self.attached_scrap.clear();self.recycle_and_clear_cached_views()}
    pub unsafe fn recycle_and_clear_cached_views(&self)->Result<(),CallbackFailure>{
        let mut index=self.cached_views.size().wrapping_sub(1);
        while index>=0{self.recycle_cached_view_at(index)?;index-=1;}
        self.cached_views.clear();self.host()?.clear_prefetch_positions();Ok(())
    }
    unsafe fn recycle_cached_view_at(&self,index:i32)->Result<(),CallbackFailure>{
        let holder=self.cached_views.get(index)?;self.add_to_pool(&holder,true)?;
        let old=self.cached_views.remove(index)?;drop(old);Ok(())
    }
    unsafe fn validate(&self,holder:&RootedHolder)->Result<bool,CallbackFailure>{
        let host=self.host()?;
        if holder.holder.has_any_flags(FLAG_REMOVED){return Ok(host.in_pre_layout());}
        let adapter=host.adapter().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let position=holder.holder.position.get();
        if position<0||position>=adapter.item_count()?{
            return Err(self.index_error(&format!("Inconsistency detected. Invalid view holder adapter position{}",holder.holder.original_text()?))?);
        }
        if !host.in_pre_layout()&&adapter.item_view_type(position)?!=holder.holder.item_view_type.get(){return Ok(false);}
        if adapter.fields().has_stable_ids(){return Ok(holder.holder.item_id.get()==adapter.item_id(position)?);}Ok(true)
    }
    unsafe fn index_error(&self,text:&str)->Result<CallbackFailure,CallbackFailure>{
        let mut message=text.to_utf16_vec();message.extend(self.host()?.exception_label()?);
        Ok(native_throwable_sdk::index_out_of_bounds_message(Some(&message)))
    }
    unsafe fn scrap_or_cache(&self,position:i32)->Result<Option<RootedHolder>,CallbackFailure>{
        let host=self.host()?;let count=self.attached_scrap.size();
        for index in 0..count{let holder=self.attached_scrap.get(index)?;
            if !holder.holder.has_any_flags(FLAG_RETURNED_FROM_SCRAP)&&holder.holder.layout_position()==position
                &&!holder.holder.has_any_flags(FLAG_INVALID)&&(host.in_pre_layout()||!holder.holder.has_any_flags(FLAG_REMOVED)){
                holder.holder.add_flags(FLAG_RETURNED_FROM_SCRAP);return Ok(Some(holder));}}
        if let Some(holder)=host.hidden_non_removed_holder(position)?{return Ok(Some(holder));}
        let count=self.cached_views.size();
        for index in 0..count{let holder=self.cached_views.get(index)?;
            if !holder.holder.has_any_flags(FLAG_INVALID)&&holder.holder.layout_position()==position
                &&!holder.holder.is_attached_to_transition_overlay()?{
                let old=self.cached_views.remove(index)?;drop(old);return Ok(Some(holder));}}
        Ok(None)
    }
    /// Original getViewForPosition's non-dry-run, FOREVER_NS call. Finite
    /// prefetch deadlines have no first-layout sender and are not fabricated.
    pub unsafe fn view_for_position(&self,position:i32)->Result<RootedHolder,CallbackFailure>{
        let host=self.host()?;
        if position<0||position>=host.item_count(){return Err(self.index_error(&format!(
            "Invalid item position {position}({position}). Item count:{}",host.item_count()))?);}
        let mut from_cache=false;
        if host.in_pre_layout(){return Err(boundary("positive pre-layout changed scrap requires its original animator path"));}
        let mut holder=self.scrap_or_cache(position)?;
        if let Some(found)=&holder{
            if !self.validate(found)?{
                found.holder.add_flags(FLAG_INVALID);
                if found.holder.is_scrap(){host.remove_detached_holder(found)?;self.unscrap(&found.holder)?;}
                else if found.holder.has_any_flags(FLAG_RETURNED_FROM_SCRAP){found.holder.set_flags(0,FLAG_RETURNED_FROM_SCRAP);}
                self.recycle_internal(found)?;holder=None;
            }else{from_cache=true;}
        }
        let adapter=host.adapter().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if holder.is_none(){
            let offset=host.offset_position(position)?;
            if offset<0||offset>=adapter.item_count()?{return Err(self.index_error(&format!(
                "Inconsistency detected. Invalid item position {position}(offset:{offset}).state:{}",host.item_count()))?);}
            let kind=adapter.item_view_type(offset)?;
            if adapter.fields().has_stable_ids(){return Err(boundary("positive stable-id scrap lookup has no AllApps producer"));}
            holder=self.pool()?.recycled_view(kind)?;
            if let Some(holder)=&holder{holder.holder.reset_internal()?;}
            if holder.is_none(){let start=native_system_time_client::nano_time();
                let created=adapter::create_view_holder(adapter.as_ref(),&host.original_view()?,kind)?;
                // The actual first icon/divider/empty-label classes are leaves;
                // Group discovery cannot be replaced by a guessed null result.
                if created.item_view.is_view_group(){return Err(boundary("nested RecyclerView discovery in a positive group item is not paired"));}
                let end=native_system_time_client::nano_time();self.pool()?.factor_in_create_time(kind,end.wrapping_sub(start))?;
                holder=Some(created);
            }
        }
        let holder=holder.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut bound=false;
        if host.in_pre_layout()&&holder.holder.has_any_flags(FLAG_BOUND){holder.holder.pre_layout_position.set(position);}
        else if !holder.holder.has_any_flags(FLAG_BOUND)||holder.holder.has_any_flags(FLAG_UPDATE|FLAG_INVALID){
            let offset=host.offset_position(position)?;self.bind(&holder,offset,position)?;bound=true;
        }
        let params=match holder.item_view.view().layout_params()?{
            None=>{let layout=host.layout_manager().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let params=layout.value.generate_default_layout_params()?;holder.item_view.view().set_layout_params(Some(&params))?;params},
            Some(params)=>{let layout=host.layout_manager().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if !layout.value.check_layout_params(&params)?{let params=layout.value.generate_layout_params(&params)?;
                    holder.item_view.view().set_layout_params(Some(&params))?;params}else{params}}
        };
        layout_params::with_params(&params,|params|{params.set_holder(Some(&holder.holder));
            params.pending_invalidate.set(from_cache&&bound);Ok(())})?;
        Ok(holder)
    }
    unsafe fn bind(&self,holder:&RootedHolder,offset:i32,position:i32)->Result<(),CallbackFailure>{
        let host=self.host()?;holder.holder.set_binding_adapter(None);
        let view=host.original_view()?;let owner=view.weak_binding()?;holder.holder.set_owner(Some(&owner));
        let kind=holder.holder.item_view_type.get();let start=native_system_time_client::nano_time();
        let temporary=holder.holder.has_any_flags(FLAG_TMP_DETACHED);
        if temporary{host.attach_temporary_for_bind(holder)?;}
        adapter::bind_view_holder(&host.adapter().ok_or_else(native_throwable_sdk::null_pointer_failure)?,holder,offset)?;
        if temporary{host.detach_temporary_after_bind(holder)?;}
        let end=native_system_time_client::nano_time();self.pool()?.factor_in_bind_time(kind,end.wrapping_sub(start))?;
        host.attach_accessibility_delegate_on_bind(holder)?;
        if host.in_pre_layout(){holder.holder.pre_layout_position.set(position);}Ok(())
    }
    pub unsafe fn quick_recycle_scrap_view(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{
        holder.holder.set_scrap_container(None,false);holder.holder.set_flags(0,FLAG_RETURNED_FROM_SCRAP);self.recycle_internal(holder)
    }
    pub unsafe fn mark_known_views_invalid(&self)->Result<(),CallbackFailure>{
        for index in 0..self.cached_views.size(){let holder=self.cached_views.get(index)?;
            holder.holder.add_flags(crate::view_holder::FLAG_UPDATE|crate::view_holder::FLAG_INVALID);holder.holder.add_full_update_payload();}
        let stable=self.host()?.adapter_has_stable_ids();
        if !stable.unwrap_or(false){self.recycle_and_clear_cached_views()?;}Ok(())
    }
    pub unsafe fn offset_position_records_for_remove(&self,start:i32,count:i32,apply_to_pre_layout:bool)->Result<(),CallbackFailure>{
        let end=start.wrapping_add(count);let mut index=self.cached_views.size().wrapping_sub(1);
        while index>=0{let holder=self.cached_views.get(index)?;let position=holder.holder.position.get();
            if position>=end{holder.holder.offset_position(count.wrapping_neg(),apply_to_pre_layout)?;}
            else if position>=start{holder.holder.add_flags(FLAG_REMOVED);self.recycle_cached_view_at(index)?;}
            index-=1;}Ok(())
    }
    pub unsafe fn view_range_update(&self,start:i32,count:i32)->Result<(),CallbackFailure>{
        let end=start.wrapping_add(count);let mut index=self.cached_views.size().wrapping_sub(1);
        while index>=0{let holder=self.cached_views.get(index)?;let position=holder.holder.position.get();
            if position>=start&&position<end{holder.holder.add_flags(FLAG_UPDATE);self.recycle_cached_view_at(index)?;}
            index-=1;}Ok(())
    }
    pub unsafe fn recycle_view(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{
        if holder.holder.has_any_flags(FLAG_TMP_DETACHED){self.host()?.remove_detached_holder(holder)?;}
        if holder.holder.is_scrap(){self.unscrap(&holder.holder)?;}
        else if holder.holder.has_any_flags(FLAG_RETURNED_FROM_SCRAP){holder.holder.set_flags(0,FLAG_RETURNED_FROM_SCRAP);}
        self.recycle_internal(holder)
    }
    pub unsafe fn recycle_internal(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{
        let host=self.host()?;
        if holder.holder.is_scrap()||holder.item_view.view().parent()?.is_some(){
            let attached=holder.item_view.view().parent()?.is_some();
            let mut message=format!("Scrapped or attached views may not be recycled. isScrap:{} isAttached:{}",holder.holder.is_scrap(),attached)
                .to_utf16_vec();message.extend(host.exception_label()?);
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));}
        if holder.holder.has_any_flags(FLAG_TMP_DETACHED){let mut message=format!(
            "Tmp detached view should be removed from RecyclerView before it can be recycled: {}",holder.holder.original_text()?)
            .to_utf16_vec();message.extend(host.exception_label()?);
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));}
        if holder.holder.has_any_flags(FLAG_IGNORE){let mut message="Trying to recycle an ignored view holder. You should first call stopIgnoringView(view) before calling recycle."
            .to_utf16_vec();message.extend(host.exception_label()?);
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));}
        let transient=!holder.holder.has_any_flags(FLAG_NOT_RECYCLABLE)&&holder.item_view.view().has_transient_state()?;
        let force=host.adapter().map_or(false,|adapter|transient&&adapter.on_failed_to_recycle_view(holder));
        let mut cached=false;let mut recycled=false;
        if force||(!holder.holder.has_any_flags(FLAG_NOT_RECYCLABLE)&&!holder.item_view.view().has_transient_state()?){
            if self.view_cache_max.get()>0&&!holder.holder.has_any_flags(FLAG_INVALID|FLAG_REMOVED|FLAG_UPDATE|FLAG_ADAPTER_POSITION_UNKNOWN){
                let mut size=self.cached_views.size();
                if size>=self.view_cache_max.get()&&size>0{self.recycle_cached_view_at(0)?;size-=1;}
                // Initial prefetch registry is the actual empty original array.
                // A populated registry needs the original indexed add ordering.
                if size>0&&!host.last_prefetch_included(holder.holder.position.get())&&host.last_prefetch_included(self.cached_views.get(size-1)?.holder.position.get()){
                    return Err(boundary("positive prefetch cache insertion ordering is not paired"));}
                self.cached_views.add(holder)?;cached=true;
            }
            if !cached{self.add_to_pool(holder,true)?;recycled=true;}
        }
        host.remove_info_record(&holder.holder)?;
        if !cached&&!recycled&&transient{native_androidx_poolingcontainer::call_on_release(&holder.item_view)?;
            holder.holder.set_binding_adapter(None);holder.holder.set_owner(None);}
        Ok(())
    }
    unsafe fn add_to_pool(&self,holder:&RootedHolder,dispatch:bool)->Result<(),CallbackFailure>{
        if holder.holder.nested_recycler_view.borrow().is_some(){return Err(boundary("positive nested RecyclerView pool ancestry is not paired"));}
        let host=self.host()?;host.restore_accessibility_delegate(holder)?;
        if dispatch{host.dispatch_view_recycled(holder)?;}
        holder.holder.set_binding_adapter(None);holder.holder.set_owner(None);
        self.pool()?.put_recycled_view(holder)
    }
    pub unsafe fn on_adapter_changed(&self,old:Option<&Rc<dyn Adapter>>,new:Option<&Rc<dyn Adapter>>,compatible:bool)->Result<(),CallbackFailure>{
        self.clear()?;self.pooling_container_detach(old,true)?;self.pool()?.on_adapter_changed(old,new,compatible)?;
        self.maybe_send_pooling_container_attach()
    }
    fn maybe_send_pooling_container_attach(&self)->Result<(),CallbackFailure>{
        // Preserve both original field reads and the attached check before the
        // actual Pool callback. No field borrow spans it.
        let pool=self.pool_field();let host=self.host()?;let adapter=host.adapter();
        if let (Some(pool),Some(adapter))=(pool,adapter){
            let receiver=host.original_view()?;
            if receiver.view().is_attached_to_window()?{
                pool.attach_for_pooling_container(&adapter)?;
            }
        }Ok(())
    }
    fn pooling_container_detach(&self,adapter:Option<&Rc<dyn Adapter>>,replaced:bool)->Result<(),CallbackFailure>{
        if let Some(pool)=self.pool_field(){
            pool.detach_for_pooling_container(adapter,replaced)?;
        }Ok(())
    }
    pub unsafe fn on_attached_to_window(&self)->Result<(),CallbackFailure>{self.maybe_send_pooling_container_attach()}
    pub unsafe fn on_detached_from_window(&self)->Result<(),CallbackFailure>{
        let count=self.cached_views.size();for index in 0..count{native_androidx_poolingcontainer::call_on_release(&self.cached_views.get(index)?.item_view)?;}
        self.pooling_container_detach(self.host()?.adapter().as_ref(),false)
    }
}};}
receiver_recycler_methods!(Recycler);
receiver_recycler_methods!(RecyclerSource<'_>);
