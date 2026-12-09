// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ChildHelper callbacks, LayoutManager child/Recycler calls and the
//! inner Recycler's enclosing-view calls. Every view is the same Frame object.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{recycler_view::{RecyclerView,RecyclerViewSource,boundary},child_helper,
    layout_manager::{self,LayoutHost,LayoutManagerObject},layout_params,
    recycler,view_holder::{RootedHolder,ViewHolder,FLAG_IGNORE,FLAG_INVALID,FLAG_REMOVED,FLAG_RETURNED_FROM_SCRAP,FLAG_TMP_DETACHED}};
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewResult,LayoutParams};
use std::rc::Rc;

impl RecyclerView{
    pub fn child_holder_optional(view:&ViewResult)->Result<Option<RootedHolder>,CallbackFailure>{
        let params=view.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        layout_params::with_params(&params,|params|{
            let holder=params.holder.borrow().clone();holder.map(|holder|ViewHolder::rooted(&holder)).transpose()
        })
    }
    pub fn child_holder(view:&ViewResult)->Result<RootedHolder,CallbackFailure>{
        let params=view.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        layout_params::with_params(&params,|params|{
            let holder=params.holder.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            ViewHolder::rooted(&holder)
        })
    }
    unsafe fn transformed_bounds(&self,child:&ViewResult)->Result<[i32;4],CallbackFailure>{
        let params=layout_manager::view_params(child)?;
        let insets=layout_params::with_params(&params,|params|Ok(params.decor_insets.get()))?;
        let geometry=child.view().geometry()?;
        let mut out=[insets[0].wrapping_neg(),insets[1].wrapping_neg(),geometry[0].wrapping_add(insets[2]),geometry[1].wrapping_add(insets[3])];
        let matrix=child.view().matrix()?;
        if !matrix.is_identity()?{
            let mut rect=[out[0]as f32,out[1]as f32,out[2]as f32,out[3]as f32];let _=matrix.map_rect(&mut rect)?;
            out=[native_java_math_sdk::floor(rect[0]as f64)as i32,native_java_math_sdk::floor(rect[1]as f64)as i32,
                native_java_math_sdk::ceil(rect[2]as f64)as i32,native_java_math_sdk::ceil(rect[3]as f64)as i32];
        }
        let bounds=child.view().bounds()?;
        out[0]=out[0].wrapping_add(bounds[0]);out[2]=out[2].wrapping_add(bounds[0]);
        out[1]=out[1].wrapping_add(bounds[1]);out[3]=out[3].wrapping_add(bounds[1]);Ok(out)
    }
}
macro_rules! receiver_child_methods{($receiver:ty)=>{impl $receiver{
    fn dispatch_child_attached(&self,view:&ViewResult)->Result<(),CallbackFailure>{
        (self.overrides.on_child_attached)(&self.rooted()?,view)?;
        if let Some(adapter)=self.adapter(){adapter.on_view_attached_to_window(&RecyclerView::child_holder(view)?)?;}
        if let Some(listeners)=self.child_attach_listeners.borrow().clone(){
            if listeners.size()?!=0{return Err(boundary("positive child-attach listener callbacks are not paired"));}}
        Ok(())
    }
    fn dispatch_child_detached(&self,view:&ViewResult)->Result<(),CallbackFailure>{
        if let Some(adapter)=self.adapter(){adapter.on_view_detached_from_window(&RecyclerView::child_holder(view)?)?;}
        if let Some(listeners)=self.child_attach_listeners.borrow().clone(){
            if listeners.size()?!=0{return Err(boundary("positive child-detach listener callbacks are not paired"));}}
        Ok(())
    }
    pub(super) fn remove_detached(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{
        if holder.holder.has_any_flags(FLAG_TMP_DETACHED){holder.holder.set_flags(0,FLAG_TMP_DETACHED);}
        else if !holder.holder.has_any_flags(FLAG_IGNORE){
            let mut text=format!("Called removeDetachedView with a view which is not flagged as tmp detached.{}",holder.holder.original_text()?)
                .to_utf16_vec();text.extend(self.exception_label()?);
            return Err(native_throwable_sdk::illegal_argument_message(Some(&text)));}
        holder.item_view.view().clear_animation()?;self.dispatch_child_detached(&holder.item_view)?;
        self.rooted()?.view().remove_detached_view(holder.item_view.view(),false)
    }
}};}
receiver_child_methods!(RecyclerView);
receiver_child_methods!(RecyclerViewSource<'_>);
macro_rules! receiver_hosts{($receiver:ty)=>{
impl child_helper::Callback for $receiver{
    fn child_count(&self)->Result<i32,CallbackFailure>{self.rooted()?.view().child_count()}
    fn child_at(&self,index:i32)->Result<Option<ViewResult>,CallbackFailure>{self.rooted()?.view().child_at(index)}
    fn index_of_child(&self,view:&ViewResult)->Result<i32,CallbackFailure>{self.rooted()?.view().index_of_child(view.view())}
    fn add_view(&self,view:&ViewResult,index:i32)->Result<(),CallbackFailure>{
        self.rooted()?.view().add_view_at(Some(view.view()),index)?;self.dispatch_child_attached(view)
    }
    fn remove_view_at(&self,index:i32)->Result<(),CallbackFailure>{
        let original=self.rooted()?;
        if let Some(view)=original.view().child_at(index)?{self.dispatch_child_detached(&view)?;view.view().clear_animation()?;}
        original.view().remove_view_at(index)
    }
    fn remove_all_views(&self)->Result<(),CallbackFailure>{
        let original=self.rooted()?;let count=original.view().child_count()?;
        for index in 0..count{let child=original.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.dispatch_child_detached(&child)?;child.view().clear_animation()?;}
        original.view().remove_all_views()
    }
    fn attach_view(&self,view:&ViewResult,index:i32,params:&LayoutParams)->Result<(),CallbackFailure>{
        let holder=RecyclerView::child_holder(view)?;
        if !holder.holder.has_any_flags(FLAG_TMP_DETACHED|FLAG_IGNORE){
            let mut text=format!("Called attach on a child which is not detached: {}",holder.holder.original_text()?)
                .to_utf16_vec();text.extend(self.exception_label()?);
            return Err(native_throwable_sdk::illegal_argument_message(Some(&text)));}
        holder.holder.set_flags(0,FLAG_TMP_DETACHED);
        self.rooted()?.view().attach_view_to_parent(view.view(),index,params)
    }
    fn detach_view(&self,index:i32)->Result<(),CallbackFailure>{
        let original=self.rooted()?;
        if let Some(view)=original.view().child_at(index)?{let holder=RecyclerView::child_holder(&view)?;
            if holder.holder.has_any_flags(FLAG_TMP_DETACHED)&&!holder.holder.has_any_flags(FLAG_IGNORE){
                let mut text=format!("called detach on an already detached child {}",holder.holder.original_text()?)
                    .to_utf16_vec();text.extend(self.exception_label()?);
                return Err(native_throwable_sdk::illegal_argument_message(Some(&text)));}
            holder.holder.add_flags(FLAG_TMP_DETACHED);}
        original.view().detach_view_from_parent(index)
    }
}
impl LayoutHost for $receiver{
    unsafe fn rooted_view(&self)->Result<ViewResult,CallbackFailure>{self.rooted()}
    unsafe fn get_view_for_position(&self,position:i32)->Result<RootedHolder,CallbackFailure>{self.recycler_in_operation().view_for_position(position)}
    unsafe fn child_count(&self)->Result<i32,CallbackFailure>{self.child_helper()?.child_count(self)}
    unsafe fn child_at(&self,index:i32)->Result<Option<ViewResult>,CallbackFailure>{self.child_helper()?.child_at(self,index)}
    unsafe fn focused_child(&self)->Result<Option<ViewResult>,CallbackFailure>{self.rooted()?.view().focused_child()}
    unsafe fn transformed_start(&self,child:&ViewResult,orientation:i32)->Result<i32,CallbackFailure>{Ok(self.transformed_bounds(child)?[if orientation==1{1}else{0}])}
    unsafe fn transformed_end(&self,child:&ViewResult,orientation:i32)->Result<i32,CallbackFailure>{Ok(self.transformed_bounds(child)?[if orientation==1{3}else{2}])}
    unsafe fn add_layout_view(&self,view:&ViewResult,mut index:i32,disappearing:bool)->Result<(),CallbackFailure>{
        let holder=RecyclerView::child_holder(view)?;
        if disappearing||holder.holder.has_any_flags(FLAG_REMOVED){return Err(boundary("positive disappearing layout record needs its original animator"));}
        self.info_store.remove_from_disappeared(&holder.holder);
        let params=layout_manager::view_params(view)?;
        if holder.holder.has_any_flags(FLAG_RETURNED_FROM_SCRAP)||holder.holder.is_scrap(){
            if holder.holder.is_scrap(){self.recycler_in_operation().unscrap(&holder.holder)?;}else{holder.holder.set_flags(0,FLAG_RETURNED_FROM_SCRAP);}
            self.child_helper()?.attach_view(self,view,index,&params,false)?;
        }else if view.view().parent()?.map_or(false,|parent|parent.is_same_view(&self.view)){
            let current=self.child_helper()?.index_of_child(self,view)?;
            if index==-1{index=LayoutHost::child_count(self)?;}
            if current==-1{let raw=self.rooted()?.view().index_of_child(view.view())?;
                let mut text=format!("Added View has RecyclerView as parent but view is not a real child. Unfiltered index:{raw}")
                    .to_utf16_vec();text.extend(self.exception_label()?);
                return Err(native_throwable_sdk::illegal_state_message(Some(&text)));}
            if current!=index{
                self.child_helper()?.detach_view(self,current)?;
                self.child_helper()?.attach_view(self,view,index,&params,false)?;
            }
        }else{self.child_helper()?.add_view(self,view,index,false)?;
            layout_params::with_params(&params,|params|{params.insets_dirty.set(true);Ok(())})?;}
        let invalidate=layout_params::with_params(&params,|params|Ok(params.pending_invalidate.get()))?;
        if invalidate{holder.item_view.view().invalidate()?;
            layout_params::with_params(&params,|params|{params.pending_invalidate.set(false);Ok(())})?;}
        Ok(())
    }
    unsafe fn detach_and_scrap_attached_views(&self)->Result<(),CallbackFailure>{
        let mut index=LayoutHost::child_count(self)?-1;
        while index>=0{let child=LayoutHost::child_at(self,index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let holder=RecyclerView::child_holder(&child)?;
            if !holder.holder.has_any_flags(FLAG_IGNORE){
                let stable=self.adapter_has_stable_ids().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if holder.holder.has_any_flags(FLAG_INVALID)&&!holder.holder.has_any_flags(FLAG_REMOVED)&&!stable{
                    self.child_helper()?.remove_view_at(self,index)?;self.recycler_in_operation().recycle_internal(&holder)?;
                }else{self.child_helper()?.detach_view(self,index)?;self.recycler_in_operation().scrap_view(&holder)?;
                    self.info_store.remove_from_disappeared(&holder.holder);}
            }index-=1;
        }Ok(())
    }
    unsafe fn remove_and_recycle_all_views(&self)->Result<(),CallbackFailure>{
        let mut index=LayoutHost::child_count(self)?-1;
        while index>=0{let view=LayoutHost::child_at(self,index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !RecyclerView::child_holder(&view)?.holder.has_any_flags(FLAG_IGNORE){self.remove_and_recycle_view_at(index)?;}index-=1;}Ok(())
    }
    unsafe fn remove_and_recycle_view_at(&self,index:i32)->Result<(),CallbackFailure>{
        let view=LayoutHost::child_at(self,index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.child_helper()?.remove_view_at(self,index)?;self.recycler_in_operation().recycle_view(&RecyclerView::child_holder(&view)?)
    }
    unsafe fn calculate_item_decorations(&self,child:&ViewResult)->Result<[i32;4],CallbackFailure>{
        let params=layout_manager::view_params(child)?;
        let (dirty,insets,holder)=layout_params::with_params(&params,|params|Ok((params.insets_dirty.get(),params.decor_insets.get(),params.holder.borrow().clone())))?;
        if !dirty{return Ok(insets);}
        if self.state.in_pre_layout.get(){let holder=holder.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if holder.has_any_flags(crate::view_holder::FLAG_UPDATE|FLAG_INVALID){return Ok(insets);}}
        layout_params::with_params(&params,|params|{params.decor_insets.set([0;4]);Ok(())})?;
        let original=self.rooted()?;let mut sum=[0i32;4];let count=self.decorations.size();
        for index in 0..count{let mut rect=[0;4];self.decorations.get(index)?.item_offsets(&mut rect,child.view(),&original,&self.state)?;
            for edge in 0..4{sum[edge]=sum[edge].wrapping_add(rect[edge]);}
            // Original mutable Rect mDecorInsets publishes each add, not only
            // an all-decorations successful suffix. A later failure keeps it.
            layout_params::with_params(&params,|params|{params.decor_insets.set(sum);Ok(())})?;
        }
        layout_params::with_params(&params,|params|{params.insets_dirty.set(false);Ok(sum)})
    }
    unsafe fn assert_not_in_layout_or_scroll(&self)->Result<(),CallbackFailure>{RecyclerView::assert_not_in_layout_or_scroll(self)}
}
};}
receiver_hosts!(RecyclerView);
receiver_hosts!(RecyclerViewSource<'_>);
impl recycler::Host for RecyclerView{
    fn adapter(&self) -> Option<Rc<dyn crate::adapter::Adapter>> { self.adapter() }
    fn adapter_has_stable_ids(&self)->Option<bool>{self.adapter_has_stable_ids()}
    fn item_count(&self)->i32{self.state.get_item_count()}
    fn in_pre_layout(&self)->bool{self.state.in_pre_layout.get()}
    fn layout_manager(&self)->Option<LayoutManagerObject>{self.layout_manager()}
    fn original_view(&self) -> Result<ViewResult, CallbackFailure> { self.view.rooted() }
    fn original_view_in_source(&self, source: &native_view_client::View) -> Result<ViewResult, CallbackFailure> {
        self.view.result_in_source(source)
    }
    unsafe fn offset_position(&self,position:i32)->Result<i32,CallbackFailure>{self.helper()?.find_position_offset(position)}
    unsafe fn hidden_non_removed_holder(&self,_position:i32)->Result<Option<RootedHolder>,CallbackFailure>{
        if self.child_helper()?.hidden_count()!=0{return Err(boundary("positive hidden holder recovery is not paired"));}Ok(None)
    }
    unsafe fn attach_temporary_for_bind(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{
        recycler::attach_temporary(holder,||self.rooted())
    }
    unsafe fn detach_temporary_after_bind(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{
        recycler::detach_temporary(holder,||self.rooted())
    }
    unsafe fn remove_detached_holder(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{self.remove_detached(holder)}
    unsafe fn remove_detached_holder_in_source(&self,holder:&RootedHolder,source:&native_view_client::View)->Result<(),CallbackFailure>{
        RecyclerViewSource{owner:self,source}.remove_detached(holder)
    }
    unsafe fn attach_accessibility_delegate_on_bind(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{
        let a11y=self.a11y.borrow().as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;a11y.attach_on_bind(holder)
    }
    unsafe fn restore_accessibility_delegate(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{
        let a11y=self.a11y.borrow().as_ref().cloned();if let Some(a11y)=a11y{a11y.restore(holder)?;}Ok(())
    }
    unsafe fn dispatch_view_recycled(&self,holder:&RootedHolder)->Result<(),CallbackFailure>{
        let count=self.recycler_listeners.size()?;if count!=0{return Err(boundary("positive RecyclerListener callback array is not paired"));}
        if let Some(adapter)=self.adapter(){adapter.on_view_recycled(holder)?;}
        self.info_store.remove_view_holder(&holder.holder)
    }
    fn remove_info_record(&self,holder:&Rc<ViewHolder>)->Result<(),CallbackFailure>{self.info_store.remove_view_holder(holder)}
    fn clear_prefetch_positions(&self){self.prefetch.clear();}
    fn last_prefetch_included(&self,position:i32)->bool{self.prefetch.includes(position)}
    unsafe fn exception_label(&self)->Result<Vec<u16>,CallbackFailure>{self.exception_label()}
}
