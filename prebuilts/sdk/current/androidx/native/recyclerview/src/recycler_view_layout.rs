// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RecyclerView's original measure/three layout steps and normal-only tails.
//! Animation/pre-layout flags are calculated from the actual animator/adapter
//! state; the real AllApps setter removes the animator before first layout.
use crate::{recycler_view::{RecyclerView,RecyclerViewSource,boundary},layout_manager::LayoutHost,
    layout_measure as measure,state::{STEP_START,STEP_LAYOUT,STEP_ANIMATIONS},
    view_holder::{FLAG_IGNORE,FLAG_TMP_DETACHED,FLAG_NOT_RECYCLABLE}};
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewResult;

impl RecyclerView{
    /// Original operation under the same already accepted actual receiver.
    /// # Safety
    /// source is this RV's complete MAIN Full, held through callbacks/CF/RETURN;
    /// it is never a finite field loan or another View's source.
    pub unsafe fn on_measure_in_source(&self,width:i32,height:i32,source:&native_view_client::View)->Result<(),CallbackFailure>{
        let Some(layout)=self.layout_manager()else{return measure::default_on_measure(source,width,height);};
        let view=self.view.result_in_source(source)?;
        let receiver=RecyclerViewSource{owner:self,source:view.view()};
        if layout.value.is_auto_measure_enabled(){
            layout.value.on_measure(&receiver,&self.state,width,height)?;
            self.last_exact_skip.set(measure::mode(width)==measure::EXACTLY&&measure::mode(height)==measure::EXACTLY);
            if self.last_exact_skip.get()||!self.has_adapter(){return Ok(());}
            if self.state.layout_step.get()==STEP_START{self.dispatch_layout_step1(&view)?;}
            layout.value.fields().set_measure_specs(width,height);self.state.is_measuring.set(true);
            self.dispatch_layout_step2(&view)?;
            layout.value.set_measured_dimension_from_children(&receiver,width,height)?;
            if layout.value.should_measure_twice(&receiver)?{
                let w=view.view().measured_size()?[0];let h=view.view().measured_size()?[1];
                layout.value.fields().set_measure_specs(measure::make_spec(w,measure::EXACTLY),measure::make_spec(h,measure::EXACTLY));
                self.state.is_measuring.set(true);self.dispatch_layout_step2(&view)?;
                layout.value.set_measured_dimension_from_children(&receiver,width,height)?;
            }
            self.last_nonexact_width.set(view.view().measured_size()?[0]);
            self.last_nonexact_height.set(view.view().measured_size()?[1]);
        }else{
            if self.has_fixed_size.get(){return layout.value.on_measure(&receiver,&self.state,width,height);}
            if self.adapter_update_during_measure.get(){
                self.start_intercept_request_layout();self.enter_layout_or_scroll();self.process_updates_and_animation_flags(&view)?;
                self.exit_layout_or_scroll()?;
                if self.state.run_predictive_animations.get(){self.state.in_pre_layout.set(true);}
                else{self.helper()?.consume_updates_in_one_pass(&receiver)?;self.state.in_pre_layout.set(false);}
                self.adapter_update_during_measure.set(false);self.stop_intercept_request_layout(false,&view)?;
            }else if self.state.run_predictive_animations.get(){let w=view.view().measured_size()?[0];
                let h=view.view().measured_size()?[1];return view.view().set_measured_dimension(w,h);}
            self.state.item_count.set(self.adapter().map(|adapter|adapter.item_count()).transpose()?.unwrap_or(0));
            self.start_intercept_request_layout();layout.value.on_measure(&receiver,&self.state,width,height)?;
            self.stop_intercept_request_layout(false,&view)?;self.state.in_pre_layout.set(false);
        }Ok(())
    }
    /// Original operation under the same already accepted actual receiver.
    /// # Safety
    /// source is this RV's complete MAIN Full, held through callbacks/CF/RETURN;
    /// it is never a finite field loan or another View's source.
    pub unsafe fn on_layout_in_source(&self,source:&native_view_client::View)->Result<(),CallbackFailure>{
        native_trace_client::trace_begin(1<<12,Some("RV OnLayout"));self.dispatch_layout(||self.view.result_in_source(source))?;
        native_trace_client::trace_end(1<<12);self.first_layout_complete.set(true);Ok(())
    }
    pub(super) unsafe fn dispatch_layout(&self,receiver:impl FnOnce()->Result<ViewResult,CallbackFailure>)->Result<(),CallbackFailure>{
        if !self.has_adapter(){self.log(5,"No adapter attached; skipping layout")?;return Ok(());}
        let Some(layout)=self.layout_manager()else{self.log(6,"No layout manager attached; skipping layout")?;return Ok(());};
        self.state.is_measuring.set(false);
        let view=receiver()?;
        let remeasure=self.last_exact_skip.get()&&(self.last_nonexact_width.get()!=view.view().geometry()?[0]
            ||self.last_nonexact_height.get()!=view.view().geometry()?[1]);
        self.last_nonexact_width.set(0);self.last_nonexact_height.set(0);self.last_exact_skip.set(false);
        if self.state.layout_step.get()==STEP_START{
            self.dispatch_layout_step1(&view)?;self.set_exact_layout_specs(&view)?;self.dispatch_layout_step2(&view)?;
        }else if self.helper()?.has_updates()||remeasure||layout.value.fields().width.get()!=view.view().geometry()?[0]
            ||layout.value.fields().height.get()!=view.view().geometry()?[1]{
            self.set_exact_layout_specs(&view)?;self.dispatch_layout_step2(&view)?;
        }else{self.set_exact_layout_specs(&view)?;}
        self.dispatch_layout_step3(&view)
    }
    unsafe fn set_exact_layout_specs(&self,view:&ViewResult)->Result<(),CallbackFailure>{
        let layout=self.layout_manager().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let w=view.view().geometry()?[0];let h=view.view().geometry()?[1];
        layout.value.fields().set_measure_specs(measure::make_spec(w,measure::EXACTLY),measure::make_spec(h,measure::EXACTLY));Ok(())
    }
    unsafe fn process_updates_and_animation_flags(&self,view:&ViewResult)->Result<(),CallbackFailure>{
        let layout=self.layout_manager().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if self.dataset_changed.get(){self.helper()?.reset()?;if self.dispatch_items_changed.get(){layout.value.on_items_changed()?;}}
        let predictive=self.animator.borrow().is_some()&&layout.value.supports_predictive_item_animations();
        if predictive{return Err(boundary("positive predictive AdapterHelper preprocessing is not selected by the null AllApps animator"));}
        let receiver=RecyclerViewSource{owner:self,source:view.view()};
        self.helper()?.consume_updates_in_one_pass(&receiver)?;
        let supported=self.items_added_removed.get()||self.items_changed.get();
        self.state.run_simple_animations.set(self.first_layout_complete.get()&&self.animator.borrow().is_some()
            &&(self.dataset_changed.get()||supported||layout.value.fields().requested_simple_animations.get())
            &&(!self.dataset_changed.get()||self.adapter_has_stable_ids().ok_or_else(native_throwable_sdk::null_pointer_failure)?));
        self.state.run_predictive_animations.set(self.state.run_simple_animations.get()&&supported&&!self.dataset_changed.get()&&predictive);Ok(())
    }
    unsafe fn dispatch_layout_step1(&self,view:&ViewResult)->Result<(),CallbackFailure>{
        self.state.assert_layout_step(STEP_START)?;
        if self.scroll_state.get()==2{return Err(boundary("positive settling remaining-scroll values are not a first-layout input"));}
        self.state.remaining_scroll_horizontal.set(0);self.state.remaining_scroll_vertical.set(0);
        self.state.is_measuring.set(false);self.start_intercept_request_layout();self.info_store.clear();self.enter_layout_or_scroll();
        self.process_updates_and_animation_flags(view)?;self.save_focus_info(view)?;
        self.state.track_old_change_holders.set(self.state.run_simple_animations.get()&&self.items_changed.get());
        self.items_added_removed.set(false);self.items_changed.set(false);
        self.state.in_pre_layout.set(self.state.run_predictive_animations.get());
        self.state.item_count.set(self.adapter().ok_or_else(native_throwable_sdk::null_pointer_failure)?.item_count()?);
        self.find_min_max_children(view)?;
        if self.state.run_simple_animations.get()||self.state.run_predictive_animations.get(){return Err(boundary("positive pre-layout animation records are not paired"));}
        self.clear_old_positions(view)?;self.exit_layout_or_scroll()?;self.stop_intercept_request_layout(false,view)?;
        self.state.layout_step.set(STEP_LAYOUT);Ok(())
    }
    unsafe fn dispatch_layout_step2(&self,view:&ViewResult)->Result<(),CallbackFailure>{
        let receiver=RecyclerViewSource{owner:self,source:view.view()};
        self.start_intercept_request_layout();self.enter_layout_or_scroll();self.state.assert_layout_step(STEP_LAYOUT|STEP_ANIMATIONS)?;
        self.helper()?.consume_updates_in_one_pass(&receiver)?;
        let adapter=self.adapter().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.state.item_count.set(adapter.item_count()?);self.state.deleted_invisible_item_count.set(0);
        let saved=self.pending_saved_state.borrow().clone();
        if saved.is_some()&&adapter.fields().can_restore_state(||adapter.item_count())?{
            return Err(boundary("positive RV SavedState restore is not paired by normal fresh Launcher create"));}
        self.state.in_pre_layout.set(false);
        self.layout_manager().ok_or_else(native_throwable_sdk::null_pointer_failure)?.value.on_layout_children(&receiver,&self.state)?;
        self.state.structure_changed.set(false);
        self.state.run_simple_animations.set(self.state.run_simple_animations.get()&&self.animator.borrow().is_some());
        self.state.layout_step.set(STEP_ANIMATIONS);self.exit_layout_or_scroll()?;self.stop_intercept_request_layout(false,view)
    }
    unsafe fn dispatch_layout_step3(&self,view:&ViewResult)->Result<(),CallbackFailure>{
        self.state.assert_layout_step(STEP_ANIMATIONS)?;self.start_intercept_request_layout();self.enter_layout_or_scroll();
        self.state.layout_step.set(STEP_START);
        if self.state.run_simple_animations.get(){return Err(boundary("positive animation information processing is not paired"));}
        let receiver=RecyclerViewSource{owner:self,source:view.view()};
        receiver.remove_and_recycle_scrap()?;
        self.state.previous_layout_item_count.set(self.state.item_count.get());self.dataset_changed.set(false);self.dispatch_items_changed.set(false);
        self.state.run_simple_animations.set(false);self.state.run_predictive_animations.set(false);
        let layout=self.layout_manager().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        layout.value.fields().requested_simple_animations.set(false);receiver.recycler_in_operation().clear_changed_scrap()?;
        if layout.value.fields().prefetch_max_observed_in_initial_prefetch.get(){
            layout.value.fields().prefetch_max_count_observed.set(0);layout.value.fields().prefetch_max_observed_in_initial_prefetch.set(false);
            receiver.recycler_in_operation().update_view_cache_size()?;}
        layout.value.on_layout_completed(&self.state)?;self.exit_layout_or_scroll()?;self.stop_intercept_request_layout(false,view)?;self.info_store.clear();
        let before=self.minmax.get();self.find_min_max_children(view)?;
        if self.minmax.get()!=before{self.dispatch_on_scrolled(0,0,view)?;}
        self.recover_focus_from_state(view)?;self.reset_focus_info();Ok(())
    }
    unsafe fn find_min_max_children(&self,view:&ViewResult)->Result<(),CallbackFailure>{
        let receiver=RecyclerViewSource{owner:self,source:view.view()};
        let count=LayoutHost::child_count(&receiver)?;if count==0{self.minmax.set([-1,-1]);return Ok(());}
        let mut min=i32::MAX;let mut max=i32::MIN;
        for index in 0..count{let child=LayoutHost::child_at(&receiver,index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let holder=Self::child_holder(&child)?;if holder.holder.has_any_flags(FLAG_IGNORE){continue;}
            let position=holder.holder.layout_position();min=min.min(position);max=max.max(position);}
        self.minmax.set([min,max]);Ok(())
    }
    unsafe fn save_focus_info(&self,view:&ViewResult)->Result<(),CallbackFailure>{
        let child=if self.preserve_focus.get()&&view.view().has_focus()?&&self.has_adapter(){view.view().focused_child()?}else{None};
        if child.is_some(){return Err(boundary("positive focused descendant/item identity save is not paired"));}
        self.reset_focus_info();Ok(())
    }
    fn reset_focus_info(&self){self.state.focused_item_id.set(-1);self.state.focused_item_position.set(-1);self.state.focused_sub_child_id.set(-1);}
    unsafe fn recover_focus_from_state(&self,view:&ViewResult)->Result<(),CallbackFailure>{
        if !self.preserve_focus.get()||!self.has_adapter()||!view.view().has_focus()?{return Ok(());}
        Err(boundary("positive RV focused-descendant recovery requires its original focus traversal"))
    }
    unsafe fn clear_old_positions(&self,view:&ViewResult)->Result<(),CallbackFailure>{
        let count=view.view().child_count()?;
        for index in 0..count{let child=view.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let holder=Self::child_holder(&child)?;if !holder.holder.has_any_flags(FLAG_IGNORE){holder.holder.clear_old_position();}}
        self.recycler.clear_old_positions()
    }

}

macro_rules! receiver_scrap_methods{($receiver:ty)=>{impl $receiver{
    pub(super) unsafe fn remove_and_recycle_scrap(&self)->Result<(),CallbackFailure>{
        let count=self.recycler_in_operation().scrap_count();let mut index=count-1;
        while index>=0{let holder=self.recycler_in_operation().scrap_at(index)?;
            if !holder.holder.has_any_flags(FLAG_IGNORE){
                holder.holder.set_is_recyclable(false)?;
                if holder.holder.has_any_flags(FLAG_TMP_DETACHED){self.remove_detached(&holder)?;}
                if self.animator.borrow().is_some(){return Err(boundary("positive scrap endAnimation has no null-animator first-layout sender"));}
                holder.holder.set_is_recyclable(true)?;self.recycler_in_operation().quick_recycle_scrap_view(&holder)?;
            }index-=1;
        }
        self.recycler_in_operation().clear_scrap()?;if count>0{self.rooted()?.view().invalidate()?;}Ok(())
    }
}};}
receiver_scrap_methods!(RecyclerView);
receiver_scrap_methods!(RecyclerViewSource<'_>);
