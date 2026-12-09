// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RV adapter/layout replacement, request interception and Runnable
//! scheduling. Core/Framework retain their own arrays, queues and identities.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{recycler_view::{RecyclerView,RecyclerViewSource,ViewRunnable,boundary},adapter::Adapter,
    layout_manager::{LayoutHost,LayoutManagerObject},view_holder::{FLAG_IGNORE,FLAG_INVALID,FLAG_UPDATE}};
use native_handler_runtime::{CallbackFailure, RunnableAction};
use std::rc::Rc;

impl RecyclerView{
    pub fn original_view_field(&self)->&native_view_client::ViewWeak{&self.view}
    /// Returns this RecyclerView's independent pool after checking the receiver.
    pub fn recycled_view_pool_in_source(&self, source: &native_view_client::View)
        -> Result<Rc<crate::recycled_view_pool::RecycledViewPool>, CallbackFailure> {
        let accepted = self.view.result_in_source(source)?;
        crate::recycler::RecyclerSource { owner: &self.recycler, source: accepted.view() }.pool()
    }
    /// Original RecyclerView.computeHorizontalScrollExtent using its actual mLayout and mState.
    /// # Safety
    /// Same original View/LayoutManager and serialized layout owner through callback/CF.
    pub unsafe fn compute_horizontal_scroll_extent(&self)->Result<i32,CallbackFailure>{
        match self.layout_manager(){Some(layout)if layout.value.can_scroll_horizontally()=>layout.value.compute_horizontal_scroll_extent(self,&self.state),_=>Ok(0)}
    }
    /// Same original metric using this callback's complete actual receiver.
    /// # Safety
    /// source is the SAME RV's accepted MAIN Full through all LayoutHost reads/CF.
    pub unsafe fn compute_horizontal_scroll_extent_in_source(&self,source:&native_view_client::View)->Result<i32,CallbackFailure>{
        match self.layout_manager(){Some(layout)if layout.value.can_scroll_horizontally()=>{
            let original=self.view.result_in_source(source)?;
            let receiver=RecyclerViewSource{owner:self,source:original.view()};
            layout.value.compute_horizontal_scroll_extent(&receiver,&self.state)
        },_=>Ok(0)}
    }
    /// Original RecyclerView.computeHorizontalScrollOffset using its actual mLayout and mState.
    /// # Safety
    /// Same original View/LayoutManager and serialized layout owner through callback/CF.
    pub unsafe fn compute_horizontal_scroll_offset(&self)->Result<i32,CallbackFailure>{
        match self.layout_manager(){Some(layout)if layout.value.can_scroll_horizontally()=>layout.value.compute_horizontal_scroll_offset(self,&self.state),_=>Ok(0)}
    }
    /// Same original metric using this callback's complete actual receiver.
    /// # Safety
    /// source is the SAME RV's accepted MAIN Full through all LayoutHost reads/CF.
    pub unsafe fn compute_horizontal_scroll_offset_in_source(&self,source:&native_view_client::View)->Result<i32,CallbackFailure>{
        match self.layout_manager(){Some(layout)if layout.value.can_scroll_horizontally()=>{
            let original=self.view.result_in_source(source)?;
            let receiver=RecyclerViewSource{owner:self,source:original.view()};
            layout.value.compute_horizontal_scroll_offset(&receiver,&self.state)
        },_=>Ok(0)}
    }
    /// Original RecyclerView.computeHorizontalScrollRange using its actual mLayout and mState.
    /// # Safety
    /// Same original View/LayoutManager and serialized layout owner through callback/CF.
    pub unsafe fn compute_horizontal_scroll_range(&self)->Result<i32,CallbackFailure>{
        match self.layout_manager(){Some(layout)if layout.value.can_scroll_horizontally()=>layout.value.compute_horizontal_scroll_range(self,&self.state),_=>Ok(0)}
    }
    /// Same original metric using this callback's complete actual receiver.
    /// # Safety
    /// source is the SAME RV's accepted MAIN Full through all LayoutHost reads/CF.
    pub unsafe fn compute_horizontal_scroll_range_in_source(&self,source:&native_view_client::View)->Result<i32,CallbackFailure>{
        match self.layout_manager(){Some(layout)if layout.value.can_scroll_horizontally()=>{
            let original=self.view.result_in_source(source)?;
            let receiver=RecyclerViewSource{owner:self,source:original.view()};
            layout.value.compute_horizontal_scroll_range(&receiver,&self.state)
        },_=>Ok(0)}
    }
    pub unsafe fn compute_vertical_scroll_extent(&self)->Result<i32,CallbackFailure>{
        match self.layout_manager(){Some(layout)if layout.value.can_scroll_vertically()=>layout.value.compute_vertical_scroll_extent(self,&self.state),_=>Ok(0)}
    }
    /// Same original metric using this callback's complete actual receiver.
    /// # Safety
    /// source is the SAME RV's accepted MAIN Full through all LayoutHost reads/CF.
    pub unsafe fn compute_vertical_scroll_extent_in_source(&self,source:&native_view_client::View)->Result<i32,CallbackFailure>{
        match self.layout_manager(){Some(layout)if layout.value.can_scroll_vertically()=>{
            let original=self.view.result_in_source(source)?;
            let receiver=RecyclerViewSource{owner:self,source:original.view()};
            layout.value.compute_vertical_scroll_extent(&receiver,&self.state)
        },_=>Ok(0)}
    }
    pub unsafe fn compute_vertical_scroll_offset(&self)->Result<i32,CallbackFailure>{
        match self.layout_manager(){Some(layout)if layout.value.can_scroll_vertically()=>layout.value.compute_vertical_scroll_offset(self,&self.state),_=>Ok(0)}
    }
    /// Returns the original metric using this callback's checked full receiver.
    pub fn compute_vertical_scroll_offset_in_source(
        &self, source: &native_view_client::View,
    ) -> Result<i32, CallbackFailure> {
        let Some(layout) = self.layout_manager().filter(|manager| manager.value.can_scroll_vertically())
            else { return Ok(0); };
        let original = self.view.result_in_source(source)?;
        let receiver = RecyclerViewSource { owner: self, source: original.view() };
        // The same actual receiver and layout object stay live through the callback.
        unsafe { layout.value.compute_vertical_scroll_offset(&receiver, &self.state) }
    }
    pub unsafe fn compute_vertical_scroll_range(&self)->Result<i32,CallbackFailure>{
        match self.layout_manager(){Some(layout)if layout.value.can_scroll_vertically()=>layout.value.compute_vertical_scroll_range(self,&self.state),_=>Ok(0)}
    }
    /// Returns the original metric using this callback's checked full receiver.
    pub fn compute_vertical_scroll_range_in_source(
        &self, source: &native_view_client::View,
    ) -> Result<i32, CallbackFailure> {
        let Some(layout) = self.layout_manager().filter(|manager| manager.value.can_scroll_vertically())
            else { return Ok(0); };
        let original = self.view.result_in_source(source)?;
        let receiver = RecyclerViewSource { owner: self, source: original.view() };
        // The same actual receiver and layout object stay live through the callback.
        unsafe { layout.value.compute_vertical_scroll_range(&receiver, &self.state) }
    }
    pub unsafe fn scroll_to_position(&self,position:i32)->Result<(),CallbackFailure>{
        if self.layout_suppressed.get(){return Ok(());}self.stop_scroll()?;
        let Some(layout)=self.layout_manager()else{return self.log(6,"Cannot scroll to position a LayoutManager set. Call setLayoutManager with a non-null argument.");};
        layout.value.scroll_to_position(position)?;let _=self.rooted()?.view().awaken_scroll_bars()?;Ok(())
    }
    fn require_layout_manager(&self)->Result<LayoutManagerObject,CallbackFailure>{
        if let Some(layout)=self.layout_manager(){return Ok(layout);}
        let mut message="RecyclerView has no LayoutManager".to_utf16_vec();message.extend(self.exception_label()?);
        Err(native_throwable_sdk::illegal_state_message(Some(&message)))
    }
    pub fn generate_default_layout_params(&self)->Result<native_view_client::LayoutParams,CallbackFailure>{
        self.require_layout_manager()?.value.generate_default_layout_params()
    }
    /// Reads the Context from this RecyclerView's accepted receiver.
    pub fn generate_layout_params_xml_in_source(&self,attributes:&native_system_resources_client::XmlParserSdkView,source:&native_view_client::View)
        ->Result<native_view_client::LayoutParams,CallbackFailure>{
        let layout=self.require_layout_manager()?;let original=self.view.result_in_source(source)?;let context=original.view().context()?;
        layout.value.generate_layout_params_xml(&context,attributes)
    }
    pub fn generate_layout_params(&self,source:&native_view_client::LayoutParams)->Result<native_view_client::LayoutParams,CallbackFailure>{
        self.require_layout_manager()?.value.generate_layout_params(source)
    }
    pub fn check_layout_params(&self,source:&native_view_client::LayoutParams)->Result<bool,CallbackFailure>{
        if !crate::layout_params::with_optional_params(source,|value|Ok(value.is_some()))?{return Ok(false);}
        self.layout_manager().ok_or_else(native_throwable_sdk::null_pointer_failure)?.value.check_layout_params(source)
    }
    /// Original View.onDraw is empty; RV's override invokes every real
    /// decoration in its original order after that empty superclass body.
    /// Original operation under the same already accepted actual receiver.
    /// # Safety
    /// source is this RV's complete MAIN Full, held through callbacks/CF/RETURN;
    /// it is never a finite field loan or another View's source.
    pub unsafe fn on_draw_in_source(&self,canvas:&native_canvas_sdk::Canvas,source:&native_view_client::View)->Result<(),CallbackFailure>{
        let view=self.view.result_in_source(source)?;let count=self.decorations.size();
        for index in 0..count{self.decorations.get(index)?.on_draw(canvas,&view,&self.state)?;}Ok(())
    }
    pub fn add_on_scroll_listener(&self, value: &Rc<crate::scroll_listener::Listener>)
        -> Result<(), CallbackFailure> {
        let existing = self.scroll_listeners.borrow().clone();
        let listeners = match existing {
            Some(listeners) => listeners,
            None => {
                let listeners = Rc::new(crate::scroll_listener::ScrollListeners::new());
                *self.scroll_listeners.borrow_mut() = Some(listeners.clone());
                listeners
            }
        };
        listeners.add(value)
    }

    pub fn remove_on_scroll_listener(&self, value: &Rc<crate::scroll_listener::Listener>) {
        let listeners = self.scroll_listeners.borrow().clone();
        if let Some(listeners) = listeners {
            listeners.remove(value);
        }
    }
    pub unsafe fn set_nested_scrolling_enabled(&self,value:bool)->Result<(),CallbackFailure>{
        let helper=self.nested.borrow().clone();let helper=match helper{Some(helper)=>helper,None=>{
            let helper=Rc::new(native_androidx_core::nested_scrolling_child_helper::NestedScrollingChildHelper::new(self.view.clone()));
            let old=self.nested.replace(Some(helper.clone()));drop(old);helper}};
        helper.set_nested_scrolling_enabled(value)
    }
    pub(super) unsafe fn log(&self,priority:i32,message:&str)->Result<(),CallbackFailure>{
        native_log_output::println(priority,Some(&"RecyclerView".to_utf16_vec()),
            Some(&message.to_utf16_vec()))?;Ok(())
    }
    pub(super) fn exception_label(&self)->Result<Vec<u16>,CallbackFailure>{
        // This common failure label is View's actual override plus the same
        // Context/Object strings. No guessed lease address/debug flag string
        // is substituted until that owner formatter is paired.
        Err(boundary("original View/Context toString exception-label producer is not paired"))
    }
    pub(super) unsafe fn assert_not_in_layout_or_scroll(&self)->Result<(),CallbackFailure>{
        self.assert_not_in_layout_or_scroll_message(None)
    }
    unsafe fn assert_not_in_layout_or_scroll_message(&self,message:Option<&str>)->Result<(),CallbackFailure>{
        if self.is_computing_layout(){if let Some(message)=message{return Err(native_throwable_sdk::illegal_state_message(Some(&message.to_utf16_vec())));}}
        if self.is_computing_layout(){let mut text="Cannot call this method while RecyclerView is computing a layout or scrolling"
            .to_utf16_vec();text.extend(self.exception_label()?);
            return Err(native_throwable_sdk::illegal_state_message(Some(&text)));}
        if self.dispatch_scroll_counter.get()>0{
            let label=self.exception_label()?;let failure=native_throwable_sdk::illegal_state_message(Some(&label));
            let readout=native_throwable_sdk::borrowed_readout(&failure).ok_or_else(||failure.clone())?;
            native_log_output::warning_with_exception_utf16(&"RecyclerView".to_utf16_vec(),
                &"Cannot call this method in a scroll callback. Scroll callbacks might be run during a measure & layout pass where you cannot change the RecyclerView data. Any method call that might change the structure of the RecyclerView or the adapter contents should be postponed to the next frame."
                    .to_utf16_vec(),readout)?;
        }Ok(())
    }
    pub unsafe fn request_layout(&self)->Result<(),CallbackFailure>{
        if self.intercept_depth.get()==0&&!self.layout_suppressed.get(){self.rooted()?.view().request_layout_super()}
        else{self.layout_deferred.set(true);Ok(())}
    }
    /// Original requestLayout forwarding this exact receiver's existing source.
    /// # Safety
    /// source is this actual RV's MAIN Full or its functional Field from an
    /// already held Selected/Member read. Keep that owning functional guard
    /// through super, callback failure and RETURN; scalar/raw metadata is invalid.
    /// This synchronous forward does not project a Field into a ViewResult or Full.
    pub unsafe fn request_layout_in_source(&self,source:&native_view_client::View)->Result<(),CallbackFailure>{
        if self.intercept_depth.get()==0&&!self.layout_suppressed.get(){
            source.request_layout_super()
        }else{self.layout_deferred.set(true);Ok(())}
    }
    pub(super) fn start_intercept_request_layout(&self){
        self.intercept_depth.set(self.intercept_depth.get().wrapping_add(1));
        if self.intercept_depth.get()==1&&!self.layout_suppressed.get(){self.layout_deferred.set(false);}
    }
    pub(super) unsafe fn stop_intercept_request_layout(&self,perform:bool,source:&native_view_client::ViewResult)->Result<(),CallbackFailure>{
        if self.intercept_depth.get()<1{self.intercept_depth.set(1);}
        if !perform&&!self.layout_suppressed.get(){self.layout_deferred.set(false);}
        if self.intercept_depth.get()==1{
            if perform&&self.layout_deferred.get()&&!self.layout_suppressed.get()&&self.layout_manager().is_some()&&self.has_adapter(){self.dispatch_layout(||self.view.result_in_source(source.view()))?;}
            if !self.layout_suppressed.get(){self.layout_deferred.set(false);}
        }
        self.intercept_depth.set(self.intercept_depth.get().wrapping_sub(1));Ok(())
    }
    pub(super) fn enter_layout_or_scroll(&self){self.layout_counter.set(self.layout_counter.get().wrapping_add(1));}
    pub(super) unsafe fn exit_layout_or_scroll(&self)->Result<(),CallbackFailure>{
        self.layout_counter.set(self.layout_counter.get().wrapping_sub(1));
        if self.layout_counter.get()<1{
            self.layout_counter.set(0);
            let flags=self.eaten_accessibility_flags.replace(0);
            if flags!=0{let a11y=self.a11y.borrow().clone();if let Some(a11y)=a11y{if a11y.is_enabled()?{
                return Err(boundary("positive deferred accessibility content-change event is not paired"));}}}
            let mut index=self.pending_accessibility.size() - 1;
            while index>=0{let holder=self.pending_accessibility.get(index)?;
                let parent=holder.item_view.view().parent()?;
                if parent.map_or(false,|parent|parent.is_same_view(&self.view))&&!holder.holder.has_any_flags(FLAG_IGNORE){
                    let state=holder.holder.pending_accessibility_state.get();if state!=-1{
                        holder.item_view.view().set_important_for_accessibility(state)?;holder.holder.pending_accessibility_state.set(-1);}}
                index-=1;
            }
            self.pending_accessibility.clear();
        }Ok(())
    }
    pub(super) unsafe fn trigger_update_processor(&self)->Result<(),CallbackFailure>{
        if self.has_fixed_size.get()&&self.attached.get(){let view=self.rooted()?;
            view.view().post_local_on_animation(self.update_runnable.clone(), self.update_runnable.token,
                &view.shared_callback_source(), &self.update_runnable.name)?;
        }else{self.adapter_update_during_measure.set(true);self.request_layout()?;}Ok(())
    }
    pub(super) unsafe fn consume_pending_updates(&self,source:&native_view_client::ViewResult)->Result<(),CallbackFailure>{
        use crate::adapter_helper::{ADD, MOVE, REMOVE, UPDATE};
        if self.first_layout_complete.get() && !self.dataset_changed.get() {
            let helper = self.helper()?;
            if !helper.has_pending_updates() { return Ok(()); }
            if helper.has_any_update_types(UPDATE) && !helper.has_any_update_types(ADD | REMOVE | MOVE) {
                native_trace_client::trace_begin(1 << 12, Some("RV PartialInvalidate"));
                let partial = (|| {
                    self.start_intercept_request_layout();
                    self.enter_layout_or_scroll();
                    helper.preprocess_item_changes(self)?;
                    if !self.layout_deferred.get() {
                        if self.has_updated_view()? {
                            self.dispatch_layout(|| self.view.result_in_source(source.view()))?;
                        } else {
                            helper.consume_postponed_updates(self)?;
                        }
                    }
                    self.stop_intercept_request_layout(true, source)?;
                    self.exit_layout_or_scroll()
                })();
                native_trace_client::trace_end(1 << 12);
                return partial;
            }
        }
        native_trace_client::trace_begin(1 << 12, Some("RV FullInvalidate"));
        let result = self.dispatch_layout(|| self.view.result_in_source(source.view()));
        native_trace_client::trace_end(1 << 12);
        result
    }

    unsafe fn has_updated_view(&self) -> Result<bool, CallbackFailure> {
        let children = self.child_helper()?;
        for index in 0..children.child_count(self)? {
            let child = children.child_at(self, index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if RecyclerView::child_holder_optional(&child)?.is_some_and(|holder|
                !holder.holder.has_any_flags(FLAG_IGNORE) && holder.holder.has_any_flags(FLAG_UPDATE)) {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub(super) unsafe fn dispatch_on_scrolled(&self,dx:i32,dy:i32,view:&native_view_client::ViewResult)->Result<(),CallbackFailure>{
        self.dispatch_scroll_counter.set(self.dispatch_scroll_counter.get().wrapping_add(1));
        let x=view.view().scroll()?[0];let y=view.view().scroll()?[1];
        view.view().on_scroll_changed(x,y,x.wrapping_sub(dx),y.wrapping_sub(dy))?;
        (self.overrides.on_scrolled)(view,dx,dy)?;
        let listeners=self.scroll_listeners.borrow().clone();if let Some(listeners)=listeners{listeners.scrolled(view,dx,dy)?;}
        self.dispatch_scroll_counter.set(self.dispatch_scroll_counter.get().wrapping_sub(1));Ok(())
    }
}
macro_rules! receiver_scroll_methods{($receiver:ty)=>{impl $receiver{
    pub unsafe fn stop_scroll(&self)->Result<(),CallbackFailure>{self.set_scroll_state(0)?;self.stop_scrollers_internal()}
    unsafe fn stop_scrollers_internal(&self)->Result<(),CallbackFailure>{
        self.rooted()?.view().remove_local_callbacks(self.flinger.runnable.clone(), self.flinger.runnable.token)?;
        self.flinger.scroller.abort_animation()?;
        if let Some(layout)=self.layout_manager(){layout.value.stop_smooth_scroller()?;}Ok(())
    }
    unsafe fn set_scroll_state(&self,value:i32)->Result<(),CallbackFailure>{
        if value==self.scroll_state.get(){return Ok(());}
        self.scroll_state.set(value);if value!=2{self.stop_scrollers_internal()?;}
        if let Some(layout)=self.layout_manager(){layout.value.on_scroll_state_changed(value)?;}
        let view=self.rooted()?;(self.overrides.on_scroll_state_changed)(&view,value)?;
        let listeners=self.scroll_listeners.borrow().clone();if let Some(listeners)=listeners{listeners.state_changed(&view,value)?;}Ok(())
    }
}};}
receiver_scroll_methods!(RecyclerView);
receiver_scroll_methods!(RecyclerViewSource<'_>);
impl RunnableAction for ViewRunnable {
    fn run(&self) -> Result<(), CallbackFailure> {
        unsafe {
            let view=self.view.rooted()?;
            let rv = (self.projection)(&view)?;
            match self.kind{0=>{if !rv.first_layout_complete.get()||view.view().is_layout_requested()?{return Ok(());}
                    if !rv.attached.get(){rv.request_layout_in_source(view.view())?;return Ok(());}
                    if rv.layout_suppressed.get(){rv.layout_deferred.set(true);return Ok(());}rv.consume_pending_updates(&view)},
                    1=>Err(boundary("positive ViewFlinger traversal is not selected by first idle layout")),
                    _=>{if let Some(animator)=rv.animator.borrow().as_ref(){animator.run_pending_animations()?;}
                        rv.posted_animator.set(false);Ok(())}
            }
        }
    }
}

macro_rules! receiver_mutator_methods{($receiver:ty)=>{impl $receiver{
    pub unsafe fn set_edge_effect_factory(&self,value:Option<Rc<dyn crate::edge_effect_factory::EdgeEffectFactory>>)->Result<(),CallbackFailure>{
        let value=value.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Own the original factory data. Its actual create operation accepts
        // the required View; the passive slot does not publish a support graph.
        let old=self.edge_factory.replace(value);drop(old);
        // Original invalidateGlows, including final old effect releases after
        // the factory assignment and without a storage loan across callbacks.
        let old=std::mem::replace(&mut *self.glows.borrow_mut(),[None,None,None,None]);drop(old);Ok(())
    }
    pub unsafe fn set_item_animator_none(&self)->Result<(),CallbackFailure>{
        {let animator=self.animator.borrow();if let Some(animator)=animator.as_ref(){animator.end_animations()?;animator.set_listener_assigned(false);}}
        let old=self.animator.replace(None);drop(old);Ok(())
    }
    pub unsafe fn set_layout_manager(&self,value:Option<LayoutManagerObject>)->Result<(),CallbackFailure>{
        let previous=self.layout_manager();let same=match(&previous,&value){(None,None)=>true,
            (Some(a),Some(b))=>Rc::ptr_eq(&a.value,&b.value),_=>false};if same{return Ok(());}
        let result:Result<(),CallbackFailure>=(||{
        self.stop_scroll()?;
        if let Some(old)=&previous{
            {let animator=self.animator.borrow();if let Some(animator)=animator.as_ref(){animator.end_animations()?;}}
            self.remove_and_recycle_all_views()?;self.remove_and_recycle_scrap()?;self.recycler_in_operation().clear()?;
            if self.attached.get(){old.value.fields().attached.set(false);old.value.on_detached_from_window(self)?;}
            old.value.fields().set_recycler_view(None)?;
            drop(self.layout.replace(None));
        }else{self.recycler_in_operation().clear()?;}
        self.child_helper()?.remove_all_views_unfiltered(self)?;
        drop(self.layout.replace(value.clone()));
        if let Some(layout)=&value{
            if layout.value.fields().recycler_view.borrow().is_some(){
                return Err(boundary("occupied LayoutManager failure needs original LayoutManager and View labels"));}
            let view=self.rooted()?;layout.value.fields().set_recycler_view(Some(&view))?;
            if self.attached.get(){layout.value.fields().attached.set(true);layout.value.on_attached_to_window(&view)?;}
        }
        self.recycler_in_operation().update_view_cache_size()?;self.request_layout()
        })();
        drop(previous);result
    }
    pub unsafe fn set_adapter(&self,value:Option<Rc<dyn Adapter>>)->Result<(),CallbackFailure>{
        if self.layout_suppressed.get(){self.suppress_layout(false)?;}
        self.set_adapter_internal(value.as_ref(), false, true)?;
        self.process_dataset_completely_changed(false)?;self.request_layout()
    }
    /// Original swapAdapter keeps its incoming Adapter through the tail.
    /// # Safety
    /// Same serialized RV owner through callback and return.
    pub unsafe fn swap_adapter(&self,value:Option<Rc<dyn Adapter>>,remove:bool)->Result<(),CallbackFailure>{
        if self.layout_suppressed.get(){self.suppress_layout(false)?;}
        self.set_adapter_internal(value.as_ref(), true, remove)?;
        self.process_dataset_completely_changed(true)?;self.request_layout()
    }
    unsafe fn suppress_layout(&self,value:bool)->Result<(),CallbackFailure>{
        if value==self.layout_suppressed.get(){return Ok(());}
        self.assert_not_in_layout_or_scroll()?;
        if value{return Err(boundary("positive RV suppressLayout touch-cancel input is not a first-layout sender"));}
        self.layout_suppressed.set(false);
        if self.layout_deferred.get()&&self.layout_manager().is_some()&&self.has_adapter(){self.request_layout()?;}
        self.layout_deferred.set(false);Ok(())
    }
    unsafe fn set_adapter_internal(
        &self, value: Option<&Rc<dyn Adapter>>, compatible: bool, remove_views: bool,
    ) -> Result<(), CallbackFailure> {
        let detach = self.adapter();
        if let Some(old) = &detach {
            old.fields().unregister(&self.observer)?;
            let detached = self.adapter().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            detached.on_detached_from_recycler_view(&self.rooted()?)?;
        }
        if !compatible || remove_views {
            self.remove_and_recycle_views()?;
        }
        self.helper()?.reset()?;
        // Select oldAdapter after reentrant detach and recycling callbacks.
        let previous = self.adapter();
        drop(self.adapter.replace(value.cloned()));
        if let Some(adapter) = value {
            adapter.fields().register(&self.observer)?;
            adapter.on_attached_to_recycler_view(&self.rooted()?)?;
        }
        if let Some(layout) = self.layout_manager() {
            let current = self.adapter();
            layout.value.on_adapter_changed(previous.as_ref(), current.as_ref())?;
        }
        // Layout callbacks may replace mAdapter. Reread it for the Recycler.
        let current = self.adapter();
        self.recycler_in_operation().on_adapter_changed(previous.as_ref(), current.as_ref(), compatible)?;
        self.state.structure_changed.set(true);
        Ok(())
    }
    unsafe fn remove_and_recycle_views(&self)->Result<(),CallbackFailure>{
        {let animator=self.animator.borrow();if let Some(animator)=animator.as_ref(){animator.end_animations()?;}}
        if self.layout_manager().is_some(){self.remove_and_recycle_all_views()?;self.remove_and_recycle_scrap()?;}
        self.recycler_in_operation().clear()
    }
    pub(super) unsafe fn process_dataset_completely_changed(&self,dispatch:bool)->Result<(),CallbackFailure>{
        self.dispatch_items_changed.set(self.dispatch_items_changed.get()||dispatch);self.dataset_changed.set(true);
        let view=self.rooted()?;let count=view.view().child_count()?;
        for index in 0..count{let child=view.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let holder=RecyclerView::child_holder(&child)?;if !holder.holder.has_any_flags(FLAG_IGNORE){holder.holder.add_flags(FLAG_UPDATE|FLAG_INVALID);}}
        self.mark_item_decor_insets_dirty()?;self.recycler_in_operation().mark_known_views_invalid()
    }
}};}
receiver_mutator_methods!(RecyclerView);
receiver_mutator_methods!(RecyclerViewSource<'_>);

impl RecyclerView{
    /// Original operation using this same already accepted RecyclerView receiver.
    /// # Safety
    /// source is this actual RV's complete MAIN Full through callbacks/CF/RETURN,
    /// never a finite field loan or another View. It is borrowed only on this stack.
    pub unsafe fn set_edge_effect_factory_in_source(&self,value:Option<Rc<dyn crate::edge_effect_factory::EdgeEffectFactory>>,source:&native_view_client::View)->Result<(),CallbackFailure>{
        RecyclerViewSource{owner:self,source}.set_edge_effect_factory(value)
    }
    /// Replaces the layout manager on this RecyclerView's accepted receiver.
    pub fn set_layout_manager_in_source(&self, value: Option<LayoutManagerObject>, source: &native_view_client::View)
        -> Result<(), CallbackFailure> {
        let accepted = self.view.result_in_source(source)?;
        unsafe { RecyclerViewSource { owner: self, source: accepted.view() }.set_layout_manager(value) }
    }
    /// Replaces the adapter on this RecyclerView's accepted receiver.
    pub fn set_adapter_in_source(&self, value: Option<Rc<dyn Adapter>>, source: &native_view_client::View)
        -> Result<(), CallbackFailure> {
        let accepted = self.view.result_in_source(source)?;
        unsafe { RecyclerViewSource { owner: self, source: accepted.view() }.set_adapter(value) }
    }
    /// Scrolls using the checked complete receiver, retaining it through layout callbacks.
    pub fn scroll_to_position_in_source(&self, position: i32, source: &native_view_client::View)
        -> Result<(), CallbackFailure> {
        let accepted = self.view.result_in_source(source)?;
        unsafe { RecyclerViewSource { owner: self, source: accepted.view() }.scroll_to_position(position) }
    }
    /// Original operation using this same already accepted RecyclerView receiver.
    /// # Safety
    /// source is this actual RV's complete MAIN Full through callbacks/CF/RETURN,
    /// never a finite field loan or another View. It is borrowed only on this stack.
    pub unsafe fn set_item_animator_none_in_source(&self,source:&native_view_client::View)->Result<(),CallbackFailure>{
        RecyclerViewSource{owner:self,source}.set_item_animator_none()
    }
    /// Original synchronous decoration edit using this actual RV receiver.
    /// # Safety
    /// source is this RV's MAIN Full or functional Field under its already held
    /// Selected/Member read. Keep that guard through callbacks/CF/RETURN; scalar
    /// metadata or a different receiver is invalid. No independent RV is returned.
    pub unsafe fn add_item_decoration_in_source(&self,value:&Rc<crate::item_decoration::Decoration>,source:&native_view_client::View)->Result<(),CallbackFailure>{
        DecorationReceiver{owner:self,source}.add_item_decoration(value)
    }
    /// Original synchronous decoration edit using this actual RV receiver.
    /// # Safety
    /// source is this RV's MAIN Full or functional Field under its already held
    /// Selected/Member read. Keep that guard through callbacks/CF/RETURN; scalar
    /// metadata or a different receiver is invalid. No independent RV is returned.
    pub unsafe fn remove_item_decoration_in_source(&self,value:&Rc<crate::item_decoration::Decoration>,source:&native_view_client::View)->Result<(),CallbackFailure>{
        DecorationReceiver{owner:self,source}.remove_item_decoration(value)
    }
    /// Swaps the adapter on this RecyclerView's accepted receiver.
    pub fn swap_adapter_in_source(&self, value: Option<Rc<dyn Adapter>>, remove: bool, source: &native_view_client::View)
        -> Result<(), CallbackFailure> {
        let accepted = self.view.result_in_source(source)?;
        unsafe { RecyclerViewSource { owner: self, source: accepted.view() }.swap_adapter(value, remove) }
    }
}

// The two finite decoration operations need only the actual View, not a
// ViewResult or a generic Full-only RecyclerViewSource. Nothing is stored.
struct DecorationReceiver<'a>{owner:&'a RecyclerView,source:&'a native_view_client::View<'a>}
impl std::ops::Deref for DecorationReceiver<'_>{
    type Target=RecyclerView;
    fn deref(&self)->&RecyclerView{self.owner}
}
impl DecorationReceiver<'_>{
    unsafe fn with_decoration_view(&self,call:impl FnOnce(&native_view_client::View)->Result<(),CallbackFailure>)->Result<(),CallbackFailure>{call(self.source)}
    unsafe fn request_layout(&self)->Result<(),CallbackFailure>{self.owner.request_layout_in_source(self.source)}
}
impl RecyclerView{
    unsafe fn with_decoration_view(&self,call:impl FnOnce(&native_view_client::View)->Result<(),CallbackFailure>)->Result<(),CallbackFailure>{
        let receiver=self.rooted()?;
        call(receiver.view())
    }
}
impl RecyclerViewSource<'_>{
    unsafe fn with_decoration_view(&self,call:impl FnOnce(&native_view_client::View)->Result<(),CallbackFailure>)->Result<(),CallbackFailure>{call(self.source)}
}
macro_rules! receiver_decoration_methods{($receiver:ty)=>{impl $receiver{
    pub unsafe fn add_item_decoration(&self,value:&Rc<crate::item_decoration::Decoration>)->Result<(),CallbackFailure>{
        if self.layout_manager().is_some(){self.assert_not_in_layout_or_scroll_message(Some("Cannot add item decoration during a scroll  or layout"))?;}
        if self.decorations.size()==0{self.with_decoration_view(|view|view.set_will_not_draw(false))?;}
        self.decorations.add(value)?;self.mark_item_decor_insets_dirty()?;self.request_layout()
    }
    pub unsafe fn remove_item_decoration(&self,value:&Rc<crate::item_decoration::Decoration>)->Result<(),CallbackFailure>{
        if self.layout_manager().is_some(){self.assert_not_in_layout_or_scroll_message(Some("Cannot remove item decoration during a scroll  or layout"))?;}
        self.decorations.remove(value);
        if self.decorations.size()==0{self.with_decoration_view(|view|view.set_will_not_draw(view.over_scroll_mode()?==2))?;}
        self.mark_item_decor_insets_dirty()?;self.request_layout()
    }
}};}
receiver_decoration_methods!(RecyclerView);
receiver_decoration_methods!(DecorationReceiver<'_>);
macro_rules! receiver_inset_methods{($receiver:ty)=>{impl $receiver{
    pub(super) unsafe fn mark_item_decor_insets_dirty(&self)->Result<(),CallbackFailure>{
        self.with_decoration_view(|view|{
            for index in 0..view.child_count()?{
                view.with_child_at(index,|child|{
                    let child=child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let params=child.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    crate::layout_params::with_params(&params,|params|{params.insets_dirty.set(true);Ok(())})
                })?;
            }
            self.recycler.mark_item_decor_insets_dirty()
        })
    }
}};}
receiver_inset_methods!(RecyclerView);
receiver_inset_methods!(RecyclerViewSource<'_>);
receiver_inset_methods!(DecorationReceiver<'_>);
