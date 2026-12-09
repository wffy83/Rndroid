// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PagedView constructor and initial page measurement/position fields.
//! Workspace composes these inherited fields on its SAME declared ViewGroup.
//! Gesture/start-transition paths are not replaced by successful empty methods.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod pages;
pub mod edge_effect;
mod touch;
mod scrolling;
pub use scrolling::ScrollAction;

use native_handler_runtime::CallbackFailure;
use native_view_client::{View,ConstructorContext};
use crate::pageindicators::page_indicator::PageIndicator;
use edge_effect::EdgeEffect;
use std::{cell::{Cell,RefCell},rc::Rc,sync::Arc};

pub const INVALID_PAGE:i32=-1;
type PageScrollCallback=Rc<dyn Fn()->Result<(),CallbackFailure>>;
// Original int[] identity survives a reentrant child.layout which replaces
// mPageScrolls. Never borrow this array across an APP/Framework virtual call.
type PageScrolls=Rc<RefCell<Vec<i32>>>;
/// Original PagedView virtual methods overridden by its actual APP subclass.
/// This is ordinary same-image Rust dispatch, not a cross-image class system.
pub trait PagedViewHost {
    fn panel_count(&self)->Result<i32,CallbackFailure>;
    fn is_workspace(&self)->bool;
    fn original_simple_class_name(&self)->&str;
    fn notify_page_switch_listener(&self,view:&View,previous:i32)->Result<(),CallbackFailure>;
    fn on_page_end_transition(&self,view:&View)->Result<(),CallbackFailure>;
    fn can_announce_page(&self,_view:&View)->Result<bool,CallbackFailure>{Ok(true)}
    fn on_page_begin_transition(&self,_view:&View)->Result<(),CallbackFailure>{
        Err(crate::boundary("selected PagedView subclass transition start is unpaired"))
    }
    fn update_dragged_on_down(&self,_view:&View,_event:native_motion_event_client::BorrowedMotionEvent<'_>)
        ->Result<(),CallbackFailure>{Err(crate::boundary("selected PagedView subclass touch-down is unpaired"))}
    fn determine_scrolling_start(&self,_view:&View,_event:native_motion_event_client::BorrowedMotionEvent<'_>)
        ->Result<(),CallbackFailure>{Err(crate::boundary("selected PagedView subclass scroll start is unpaired"))}
    fn defer_scroll_action(&self,_view:&View,_action:ScrollAction)->Result<(),CallbackFailure>{
        Err(crate::boundary("selected PagedView subclass deferred scroll is unpaired"))
    }
    fn on_not_snapping_in_free_scroll(&self, _view: &View, _paged: &PagedView)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn adjust_page_scrolls(&self, _view: &View, _scrolls: &mut [i32])
        -> Result<(), CallbackFailure> { Ok(()) }
    fn adjusted_page_bounds(&self, _view: &View, _index: i32, _child: &native_view_client::ViewResult,
        bounds: [i32; 2]) -> Result<[i32; 2], CallbackFailure> { Ok(bounds) }
    fn scroll_bounds(&self, view: &View, paged: &PagedView)
        -> Result<[i32; 2], CallbackFailure> { Ok([0, paged.compute_max_scroll(view)?]) }
}
pub struct PagedView {
    pub page_state:Arc<pages::PageState>,
    first_layout:Cell<bool>,current_page_scroll_diff:Cell<i32>,current_scroll_over_page:Cell<i32>,
    next_page:Cell<i32>,max_scroll:Cell<i32>,min_scroll:Cell<i32>,page_spacing:Cell<i32>,
    scroller:RefCell<Option<native_over_scroller_client::OverScroller>>,
    page_scrolls:RefCell<Option<PageScrolls>>,on_page_scrolls_initialized:RefCell<Vec<PageScrollCallback>>,
    page_scroll_callbacks_mod_count:Cell<i32>,
    touch_slop:Cell<i32>,page_slop:Cell<i32>,maximum_velocity:Cell<i32>,
    fling_threshold_velocity:Cell<i32>,easy_fling_threshold_velocity:Cell<i32>,
    min_fling_velocity:Cell<i32>,min_snap_velocity:Cell<i32>,page_snap_animation_duration:Cell<i32>,
    page_indicator_view_id:Cell<i32>,
    page_indicator:RefCell<Option<PageIndicator>>,
    pub insets:Cell<[i32;4]>,is_rtl:Cell<bool>,primary_axis:Cell<usize>,is_layout_valid:Cell<bool>,
    edge_glow_left:RefCell<Option<EdgeEffect>>,edge_glow_right:RefCell<Option<EdgeEffect>>,
    is_page_in_transition:Cell<bool>,is_being_dragged:Cell<bool>,allow_over_scroll:Cell<bool>,
    active_pointer_id:Cell<i32>,free_scroll:Cell<bool>,tmp_int_pair:Cell<[i32;2]>,
    down_motion:Cell<[f32;2]>,down_primary:Cell<f32>,last_motion:Cell<i32>,total_motion:Cell<f32>,
    allow_easy_fling:Cell<bool>,velocity_tracker:RefCell<Option<native_velocity_tracker_client::VelocityTracker>>,
    on_transition_end:RefCell<Option<PageScrollCallback>>,
}
impl PagedView {
    /// Original logical page visibility, distinct from the geometric layer range.
    pub fn is_visible(&self,view:&View,host:&dyn PagedViewHost,child:&View)->Result<bool,CallbackFailure>{
        let index=view.index_of_child(child)?;
        Ok(Self::leftmost_visible_page_for_index(index,host.panel_count()?)?==self.current_page())
    }
    pub(crate) fn request_child_rectangle(&self, view: &View, host: &dyn PagedViewHost,
        child: &View, immediate: bool) -> Result<bool, CallbackFailure> {
        let page = view.index_of_child(child)?;
        let visible = Self::leftmost_visible_page_for_index(page, host.panel_count()?)? == self.current_page();
        if visible && self.scroller_is_finished()? { return Ok(false); }
        if immediate {
            self.set_current_page(view, host, page, -1)?;
        } else {
            self.snap_to_page_with_default_duration(view, host, page)?;
        }
        Ok(true)
    }
    /// Original IntSet of visible page indices is chosen before child callbacks.
    pub fn cancel_current_page_long_press(&self,view:&View,host:&dyn PagedViewHost)->Result<(),CallbackFailure>{
        let start=Self::leftmost_visible_page_for_index(self.current_page(),host.panel_count()?)?;
        let panels=host.panel_count()?;let count=view.child_count()?;
        let mut indices=Vec::new();let mut page=start;
        while page<start.wrapping_add(panels)&&page<count{indices.push(page);page=page.wrapping_add(1);}
        for page in indices{if let Some(child)=view.child_at(page)?{child.view().cancel_long_press()?;}}
        Ok(())
    }
    /// Original public draw: superclass, edge effects, then transition retirement.
    pub unsafe fn draw(&self,view:&View,host:&dyn PagedViewHost,canvas:&native_canvas_sdk::Canvas)
        ->Result<(),CallbackFailure>{
        view.super_draw(canvas)?;
        if host.is_workspace()&&self.allow_over_scroll.get()&&(!self.edge_glow_right.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_finished()?
            ||!self.edge_glow_left.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_finished()?){
            let bounds=view.bounds()?;let width=bounds[2].wrapping_sub(bounds[0]);let height=bounds[3].wrapping_sub(bounds[1]);
            // Private edge members have no APP callbacks or replaceable outward sources.
            let left=self.edge_glow_left.borrow();let left=left.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !left.is_finished()?{
                let saved=canvas.save()?;canvas.rotate(-90.)?;
                canvas.translate(height.wrapping_neg()as f32,self.min_scroll.get().min(view.scroll()?[0])as f32)?;
                left.set_size(height,width)?;if unsafe { left.draw(canvas) }?{view.post_invalidate_on_animation()?;}
                canvas.restore_to_count(saved)?;
            }
            let right=self.edge_glow_right.borrow();let right=right.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !right.is_finished()?{
                let saved=canvas.save()?;canvas.rotate_pivot(90.,width as f32,0.)?;
                canvas.translate(width as f32,self.max_scroll.get().max(view.scroll()?[0]).wrapping_neg()as f32)?;
                right.set_size(height,width)?;if unsafe { right.draw(canvas) }?{view.post_invalidate_on_animation()?;}
                canvas.restore_to_count(saved)?;
            }
        }
        self.page_end_transition(view,host)
    }
    pub(crate) unsafe fn translated_edge_shift(&self, view: &View) -> Result<f32, CallbackFailure> {
        if !self.allow_over_scroll.get() { return Ok(0.0); }
        let geometry = view.geometry()?;
        let axis = self.primary_axis.get();
        let size = geometry[axis];
        if size == 0 { return Ok(0.0); }
        let mut shift = 0.0;
        for left in [true, false] {
            let (active, distance) = self.edge(left, |edge| {
                if edge.is_finished()? { return Ok((false, 0.0)); }
                edge.set_size(geometry[1 - axis], size)?;
                match edge {
                    EdgeEffect::Translate(edge) => unsafe { edge.translation_shift() },
                    EdgeEffect::Compat(_) => Err(crate::boundary("translated overscroll requires TranslateEdgeEffect")),
                }
            })?;
            if active {
                view.post_invalidate_on_animation()?;
                shift += if left { distance } else { -distance };
            }
        }
        Ok(shift)
    }
    /// Native zero values and the original PagedView instance initializers.
    /// This is not a substitute usable constructor; initialize follows actual super.
    pub fn uninitialized(page_state:Arc<pages::PageState>)->Self{
        Self{page_state,first_layout:Cell::new(true),current_page_scroll_diff:Cell::new(0),
            current_scroll_over_page:Cell::new(0),next_page:Cell::new(INVALID_PAGE),
            max_scroll:Cell::new(0),min_scroll:Cell::new(0),page_spacing:Cell::new(0),
            scroller:RefCell::new(None),page_scrolls:RefCell::new(None),on_page_scrolls_initialized:RefCell::new(Vec::new()),
            page_scroll_callbacks_mod_count:Cell::new(0),
            touch_slop:Cell::new(0),page_slop:Cell::new(0),maximum_velocity:Cell::new(0),
            fling_threshold_velocity:Cell::new(0),easy_fling_threshold_velocity:Cell::new(0),
            min_fling_velocity:Cell::new(0),min_snap_velocity:Cell::new(0),page_snap_animation_duration:Cell::new(0),
            page_indicator_view_id:Cell::new(0),page_indicator:RefCell::new(None),
            insets:Cell::new([0;4]),is_rtl:Cell::new(false),primary_axis:Cell::new(0),is_layout_valid:Cell::new(false),
            edge_glow_left:RefCell::new(None),edge_glow_right:RefCell::new(None),
            is_page_in_transition:Cell::new(false),is_being_dragged:Cell::new(false),allow_over_scroll:Cell::new(true),
            active_pointer_id:Cell::new(-1),free_scroll:Cell::new(false),tmp_int_pair:Cell::new([0;2]),
            down_motion:Cell::new([0.;2]),down_primary:Cell::new(0.),last_motion:Cell::new(0),total_motion:Cell::new(0.),
            allow_easy_fling:Cell::new(false),velocity_tracker:RefCell::new(None),on_transition_end:RefCell::new(None)}
    }
    /// Original constructor body after ViewGroup(context,attrs,style) returns.
    /// Each field assignment retains only its original inward relationship.
    pub fn initialize(&self,view:&View,context:&ConstructorContext,
        attrs:Option<&native_system_resources_client::XmlParserSdkView>,style:i32)
        ->Result<(),CallbackFailure>{
        self.initialize_with_edge_factory(view,context,attrs,style,EdgeEffect::compat)
    }
    /// Original virtual initEdgeEffect is invoked at each original allocation
    /// point. Recents supplies Translate; Workspace retains the ordinary subclass.
    pub fn initialize_with_edge_factory(&self,view:&View,context:&ConstructorContext,
        attrs:Option<&native_system_resources_client::XmlParserSdkView>,style:i32,
        factory:fn(&ConstructorContext)->Result<EdgeEffect,CallbackFailure>)
        ->Result<(),CallbackFailure>{
        let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut parser=attrs.map(|attrs|native_system_resources_client::XmlResourceParser::from_sdk_view(attrs.clone())
            .map_err(|_|crate::boundary("PagedView received an invalid original AttributeSet"))).transpose()?;
        let mut attributes=match parser.as_mut(){
            Some(parser)=>theme.obtain_styled_attributes_xml_classified(parser,&crate::r::PAGEDVIEW,style as u32,0)?,
            None=>theme.obtain_styled_attributes_null_classified(&crate::r::PAGEDVIEW,style as u32,0)?,
        };
        self.page_indicator_view_id.set(attributes.get_resource_id_classified(crate::r::PAGEDVIEW_PAGEINDICATOR,-1)?);
        attributes.recycle_classified()?;
        view.set_haptic_feedback_enabled(false)?;
        let resources=view.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.is_rtl.set(crate::utilities::Utilities::is_rtl(&resources)?);
        let curve=crate::image::class_fields()?.interpolator_fields.scroll();
        let scroller=native_over_scroller_client::OverScroller::new(context,Some(&curve))?;
        let retired=self.scroller.replace(Some(scroller));drop(retired);
        self.page_state.set_current_page(0);self.current_scroll_over_page.set(0);
        let configuration=native_view_configuration_client::ViewConfiguration::get(context)?;
        self.touch_slop.set(configuration.scaled_touch_slop()?);
        self.page_slop.set(configuration.scaled_paging_touch_slop()?);
        self.maximum_velocity.set(configuration.scaled_maximum_fling_velocity()?);
        self.update_velocity_values(view)?;
        // These must use getContext(), not necessarily the incoming Context
        // alias if the same original View constructor selected a themed wrapper.
        let context=view.context()?;
        let left=factory(&context)?;let retired=self.edge_glow_left.replace(Some(left));drop(retired);
        let context=view.context()?;
        let right=factory(&context)?;let retired=self.edge_glow_right.replace(Some(right));drop(retired);
        view.set_default_focus_highlight_enabled(false)?;view.set_will_not_draw(false)
    }
    pub fn update_velocity_values(&self,view:&View)->Result<(),CallbackFailure>{
        let resources=view.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.fling_threshold_velocity.set(resources.dimension(crate::r::FLING_THRESHOLD_VELOCITY).map_err(|error|error.into_callback_failure())?);
        self.easy_fling_threshold_velocity.set(resources.dimension(crate::r::EASY_FLING_THRESHOLD_VELOCITY).map_err(|error|error.into_callback_failure())?);
        self.min_fling_velocity.set(resources.dimension(crate::r::MIN_FLING_VELOCITY).map_err(|error|error.into_callback_failure())?);
        self.min_snap_velocity.set(resources.dimension(crate::r::MIN_PAGE_SNAP_VELOCITY).map_err(|error|error.into_callback_failure())?);
        self.page_snap_animation_duration.set(resources.integer(crate::r::CONFIG_PAGESNAPANIMATIONDURATION).map_err(|error|error.into_callback_failure())?);Ok(())
    }
    /// Original visible child range, with current translations and shared output fields.
    pub fn visible_children_range(&self,view:&View)->Result<[i32;2],CallbackFailure>{
        let mut left=0.;let mut right=view.measured_size()?[0]as f32;let scale=view.scale_x()?;
        if scale<1.&&scale>0.{let mid=(view.measured_size()?[0]/2)as f32;
            left=mid-(mid-left)/scale;right=mid+(right-mid)/scale;}
        let mut range=[-1,-1];let count=view.child_count()?;
        for index in 0..count{
            let child=view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let position=child.view().bounds()?[0]as f32+child.view().translation_x()?-view.scroll()?[0]as f32;
            if position<=right&&position+child.view().measured_size()?[0]as f32>=left{
                if range[0]==-1{range[0]=index;}range[1]=index;
            }
        }
        self.tmp_int_pair.set(range);Ok(range)
    }
    pub fn current_page(&self)->i32{self.page_state.current_page()}
    pub fn set_enable_free_scroll(&self,view:&View,host:&dyn PagedViewHost,free_scroll:bool)
        ->Result<(),CallbackFailure>{
        let previous=self.free_scroll.get();if previous==free_scroll{return Ok(());}
        self.free_scroll.set(free_scroll);
        if free_scroll{
            self.set_current_page(view,host,self.next_page(),INVALID_PAGE)?;
        }else if previous&&self.scroll_for_page(view,self.next_page())?!=self.primary_scroll(view)?{
            self.snap_to_page(view,host,self.next_page(),self.page_snap_animation_duration.get())?;
        }
        Ok(())
    }
    pub fn next_page(&self)->i32{let next=self.next_page.get();if next!=INVALID_PAGE{next}else{self.current_page()}}
    pub fn pending_page(&self) -> Option<i32> {
        let page = self.next_page.get();
        (page != INVALID_PAGE).then_some(page)
    }
    pub fn page_indicator_view_id(&self)->i32{self.page_indicator_view_id.get()}
    pub fn page_indicator(&self)->Option<PageIndicator>{self.page_indicator.borrow().clone()}
    /// Original parent.findViewById assignment precedes the actual nullable
    /// receiver's setMarkersCount call; no cached parent or substitute View.
    pub fn init_parent_views(&self,view:&View,parent:&View,host:&dyn PagedViewHost)->Result<(),CallbackFailure>{
        if self.page_indicator_view_id.get()>-1{
            let incoming=parent.find_view_by_id(self.page_indicator_view_id.get())?
                .map(|value|PageIndicator::from_result(value)).transpose()?;
            let old=self.page_indicator.replace(incoming);drop(old);
            let indicator=self.page_indicator().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            indicator.set_markers_count(java_divide(view.child_count()?,host.panel_count()?)?)?;
        }Ok(())
    }
    pub fn notify_page_switch_listener(&self)->Result<(),CallbackFailure>{
        if let Some(indicator)=self.page_indicator(){indicator.set_active_marker(self.next_page())?;}Ok(())
    }
    pub fn dispatch_page_count_changed(&self,view:&View,host:&dyn PagedViewHost)->Result<(),CallbackFailure>{
        if let Some(indicator)=self.page_indicator(){
            indicator.set_markers_count(java_divide(view.child_count()?,host.panel_count()?)?)?;
        }view.invalidate()
    }
    pub fn on_view_added(&self,view:&View,host:&dyn PagedViewHost)->Result<(),CallbackFailure>{
        // Original ViewGroup superclass body is empty. Its hierarchy listener
        // remains the Framework dispatchViewAdded suffix, after this callback.
        self.dispatch_page_count_changed(view,host)
    }
    pub fn on_view_removed(&self,view:&View,host:&dyn PagedViewHost,callback:PageScrollCallback)
        ->Result<(),CallbackFailure>{
        self.run_on_page_scrolls_initialized(view,callback)?;
        self.dispatch_page_count_changed(view,host)
    }
    pub fn validate_current_page_after_remove(&self,view:&View,host:&dyn PagedViewHost)->Result<(),CallbackFailure>{
        let page=self.validate_new_page(view,host,self.current_page())?;
        self.page_state.set_current_page(page);self.current_scroll_over_page.set(self.current_page());Ok(())
    }
    pub fn scroller_is_finished(&self)->Result<bool,CallbackFailure>{self.scroller()?.is_finished()}
    pub(crate) fn scroller(&self)->Result<native_over_scroller_client::OverScroller,CallbackFailure>{
        self.scroller.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub fn is_first_layout(&self)->bool{self.first_layout.get()}
    pub fn is_rtl(&self)->bool{self.is_rtl.get()}
    pub(crate) fn set_orientation(&self, primary_axis: usize, rtl: bool) {
        self.primary_axis.set(primary_axis);
        self.is_rtl.set(rtl);
    }
    /// Retire offsets and input captured in the old orientation before laying out the same page.
    pub(crate) fn cancel_orientation_scroll(&self, view: &View, host: &dyn PagedViewHost)
        -> Result<(), CallbackFailure> {
        self.reset_touch_state()?;
        for field in [&self.edge_glow_left, &self.edge_glow_right] {
            field.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.finish()?;
        }
        self.abort_scroller_animation(view, host, true)?;
        self.current_page_scroll_diff.set(0);
        self.page_scrolls.borrow_mut().take();
        Ok(())
    }
    pub(crate) fn scroll_bounds(&self) -> [i32; 2] {
        [self.min_scroll.get(), self.max_scroll.get()]
    }
    fn primary_scroll(&self, view: &View) -> Result<i32, CallbackFailure> {
        Ok(view.scroll()?[self.primary_axis.get()])
    }
    fn primary_scale(&self, view: &View) -> Result<f32, CallbackFailure> {
        if self.primary_axis.get() == 0 { view.scale_x() } else { view.scale_y() }
    }
    pub fn is_page_in_transition(&self)->bool{self.is_page_in_transition.get()}
    pub fn set_current_page_field(&self,page:i32){self.page_state.set_current_page(page);}
    pub fn on_scroll_changed(&self,view:&View,host:&dyn PagedViewHost)->Result<(),CallbackFailure>{
        // Original PagedView deliberately does not call View.onScrollChanged.
        // Programmatic first-layout scroll happens before startScroll and uses
        // this true finished branch; no destination is guessed from mCurrentPage.
        if self.scroller()?.is_finished()?{return Ok(());}
        let page=self.destination_page(view,host,self.primary_scroll(view)?)?;
        if page>=0&&page!=self.current_scroll_over_page.get(){
            self.current_scroll_over_page.set(page);
            // Workspace inherits PagedView's empty onScrollOverPageChanged.
        }
        Ok(())
    }
    /// Original PagedView.scrollTo clamp followed by the real View superclass.
    pub fn scroll_to(&self,view:&View,x:i32,y:i32)->Result<(),CallbackFailure>{
        let mut offsets = [x, y];
        let axis = self.primary_axis.get();
        offsets[axis] = java_bound_to_range(offsets[axis], self.min_scroll.get(), self.max_scroll.get());
        offsets[1 - axis] = java_bound_to_range(offsets[1 - axis], 0, self.max_scroll.get());
        view.scroll_to(offsets[0], offsets[1])
    }
    fn scroll_primary_to(&self, view: &View, position: i32, secondary: i32)
        -> Result<(), CallbackFailure> {
        let mut offsets = [secondary; 2];
        offsets[self.primary_axis.get()] = position;
        self.scroll_to(view, offsets[0], offsets[1])
    }
    pub fn update_current_page_scroll(&self,view:&View,host:&dyn PagedViewHost)->Result<(),CallbackFailure>{
        let current=self.current_page();let mut new_position=0;
        if current>=0&&current<view.child_count()?{
            new_position=self.scroll_for_page(view,current)?.wrapping_add(self.current_page_scroll_diff.get());}
        self.scroll_primary_to(view,new_position,0)?;
        let scroller=self.scroller()?;
        let start=scroller.current_x()?;
        // Original evaluates getCurrX again for dx; this is not finalX/abort.
        scroller.start_scroll(start,0,new_position.wrapping_sub(scroller.current_x()?),0)?;
        self.force_finish_scroller(view,host)
    }
    pub fn force_finish_scroller(&self,view:&View,host:&dyn PagedViewHost)->Result<(),CallbackFailure>{
        self.scroller()?.force_finished(true)?;self.next_page.set(INVALID_PAGE);
        self.page_end_transition(view,host)
    }
    pub fn abort_scroller_animation(&self,view:&View,host:&dyn PagedViewHost,reset_next:bool)
        ->Result<(),CallbackFailure>{
        self.scroller()?.abort_animation()?;
        // PagedView.onScrollerAnimationAborted is genuinely empty; Workspace
        // does not override it in this actual first-layout class.
        if reset_next{self.next_page.set(INVALID_PAGE);self.page_end_transition(view,host)?;}Ok(())
    }
    pub fn page_end_transition(&self,view:&View,host:&dyn PagedViewHost)->Result<(),CallbackFailure>{
        if self.is_page_in_transition.get()&&!self.is_being_dragged.get()&&self.scroller()?.is_finished()?
            &&(!view.is_shown()?||(self.edge_glow_left.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_finished()?
                &&self.edge_glow_right.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_finished()?)){
            self.is_page_in_transition.set(false);host.on_page_end_transition(view)?;
        }Ok(())
    }
    pub fn set_current_page(&self,view:&View,host:&dyn PagedViewHost,page:i32,override_previous:i32)
        ->Result<(),CallbackFailure>{
        if !self.scroller()?.is_finished()?{self.abort_scroller_animation(view,host,true)?;}
        if view.child_count()?==0{return Ok(());}
        let previous=if override_previous!=INVALID_PAGE{override_previous}else{self.current_page()};
        let actual=self.validate_new_page(view,host,page)?;
        self.page_state.set_current_page(actual);self.current_scroll_over_page.set(actual);
        self.update_current_page_scroll(view,host)?;
        host.notify_page_switch_listener(view,previous)?;view.invalidate()
    }
    fn validate_new_page(&self,view:&View,host:&dyn PagedViewHost,mut page:i32)->Result<i32,CallbackFailure>{
        let direction=if self.is_rtl.get(){-1}else{1};let mut current=self.scroll_for_page(view,page)?;
        while current<self.min_scroll.get(){
            page=page.wrapping_add(direction);let previous=current;current=self.scroll_for_page(view,page)?;
            if current<=previous{native_log_output::error_nullable(native_log_output::MAIN,Some(&"PagedView".to_utf16_vec()),
                Some(&"validateNewPage: failed to find a page > mMinScrollX".to_utf16_vec()))?;break;}
        }
        while current>self.max_scroll.get(){
            page=page.wrapping_sub(direction);let previous=current;current=self.scroll_for_page(view,page)?;
            if current>=previous{native_log_output::error_nullable(native_log_output::MAIN,Some(&"PagedView".to_utf16_vec()),
                Some(&"validateNewPage: failed to find a page < mMaxScrollX".to_utf16_vec()))?;break;}
        }
        page=java_bound_to_range(page,0,view.child_count()?.wrapping_sub(1));
        let panels=host.panel_count()?;
        if panels>1{page=Self::leftmost_visible_page_for_index(page,panels)?;}Ok(page)
    }
    pub fn compute_max_scroll(&self,view:&View)->Result<i32,CallbackFailure>{
        let count=view.child_count()?;
        if count>0{self.scroll_for_page(view,if self.is_rtl.get(){0}else{count-1})}else{Ok(0)}
    }
    pub fn page_spacing(&self) -> i32 {
        self.page_spacing.get()
    }
    pub fn set_page_spacing(&self,view:&View,spacing:i32)->Result<(),CallbackFailure>{
        self.page_spacing.set(spacing);self.is_layout_valid.set(false);view.request_layout()
    }
    /// Same PagedView.getScrollProgress used by Workspace's first layout and
    /// page alpha/scroll fields. Preserve wrapping int distances, float divide
    /// (including zero/NaN) and Android Math's NaN/signed-zero min/max rules.
    pub fn scroll_progress(&self,view:&View,host:&dyn PagedViewHost,center:i32,
        child:&View,page:i32)->Result<f32,CallbackFailure>{
        let axis = self.primary_axis.get();
        let half=view.measured_size()?[axis]/2;
        let delta=center.wrapping_sub(self.scroll_for_page(view,page)?.wrapping_add(half));
        let panels=host.panel_count()?;let count=view.child_count()?;
        let mut adjacent=page.wrapping_add(panels);
        if delta<0&&!self.is_rtl.get()||delta>0&&self.is_rtl.get(){adjacent=page.wrapping_sub(panels);}
        let distance=if adjacent<0||adjacent>count.wrapping_sub(1){
            child.measured_size()?[axis].wrapping_add(self.page_spacing.get()).wrapping_mul(panels)
        }else{self.scroll_for_page(view,adjacent)?.wrapping_sub(self.scroll_for_page(view,page)?).wrapping_abs()};
        let progress=delta as f32/(distance as f32*1.0);
        Ok(native_java_math_sdk::max_float(native_java_math_sdk::min_float(progress,1.0),-1.0))
    }
    pub fn is_page_scrolls_initialized(&self,view:&View)->Result<bool,CallbackFailure>{
        let values=self.page_scrolls.borrow().clone();
        let Some(values)=values else{return Ok(false);};
        let length=values.borrow().len();Ok(length==view.child_count()? as usize)
    }
    pub fn scroll_for_page(&self,view:&View,index:i32)->Result<i32,CallbackFailure>{
        if !self.is_page_scrolls_initialized(view)?||index<0{return Ok(0);}
        let values=self.page_scrolls.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value=values.borrow().get(index as usize).copied();Ok(value.unwrap_or(0))
    }
    pub fn layout_transition_offset_for_page(&self,view:&View,index:i32)->Result<i32,CallbackFailure>{
        if !self.is_page_scrolls_initialized(view)?{return Ok(0);}
        let values=self.page_scrolls.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let length=values.borrow().len();if index<0||index as usize>=length{return Ok(0);}
        let child=view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let axis = self.primary_axis.get();
        let padding=view.geometry()?;let offset=if self.is_rtl.get(){padding[4 + axis]}else{padding[2 + axis]};
        let baseline=values.borrow().get(index as usize).copied().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?
            .wrapping_add(offset);
        let position = if axis == 0 { child.view().x()? }
            else { child.view().bounds()?[1] as f32 + child.view().translation_y()? };
        Ok((position - baseline as f32) as i32)
    }
    pub fn leftmost_visible_page_for_index(index:i32,panels:i32)->Result<i32,CallbackFailure>{
        if panels==0{return Err(native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec())));}
        Ok(index.wrapping_sub(Self::java_remainder(index,panels)?))
    }
    /// Original first measure; the Framework measures the real children using
    /// their same LayoutParams and original getChildMeasureSpec implementation.
    pub fn measure(&self,view:&View,width:i32,height:i32,panels:i32)->Result<(),CallbackFailure>{
        let width_size=width&0x3fff_ffff;let height_size=height&0x3fff_ffff;
        if view.child_count()?==0||width as u32>>30==0||height as u32>>30==0||width_size<=0||height_size<=0{
            return view.on_measure_super(width,height);
        }
        let insets=self.insets.get();let geometry=view.geometry()?;
        if panels==0{return Err(native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec())));}
        let page_width=width_size.wrapping_sub(insets[0]).wrapping_sub(insets[2]).wrapping_sub(geometry[2])
            .wrapping_sub(geometry[4])/panels;
        let page_width=page_width.wrapping_add(geometry[2]).wrapping_add(geometry[4]);
        let page_height=height_size.wrapping_sub(insets[1]).wrapping_sub(insets[3]);
        view.measure_children(exact(page_width),exact(page_height))?;
        view.set_measured_dimension(width_size,height_size)
    }
    /// Actual PortraitPagedViewHandler child bounds and SIMPLE_SCROLL_LOGIC.
    /// The optional original virtual getChildGap is supplied by the subclass;
    /// no copied geometry or second page list is stored in Workspace.
    fn get_page_scrolls(&self,view:&View,out:&PageScrolls,layout_children:bool,
        host:&dyn PagedViewHost,gap:&dyn Fn(i32,i32)->i32)->Result<bool,CallbackFailure>{
        let count=view.child_count()?;let rtl=self.is_rtl.get();
        let geometry=view.geometry()?;let measured=view.measured_size()?;let insets=self.insets.get();
        let axis = self.primary_axis.get();
        let cross = 1 - axis;
        let center=geometry[2 + cross].wrapping_add(measured[cross]).wrapping_add(insets[cross])
            .wrapping_sub(insets[2 + cross]).wrapping_sub(geometry[4 + cross])/2;
        let start_offset=insets[axis].wrapping_add(geometry[2 + axis]);
        let end_offset=geometry[axis].wrapping_sub(geometry[4 + axis]).wrapping_sub(insets[2 + axis]);
        let panels=host.panel_count()?;
        let delta:i32=if rtl{-1}else{1};let end=if rtl{-1}else{count};let mut index=if rtl{count-1}else{0};
        let mut child_start=start_offset;let mut changed=false;
        while index!=end{
            let child=view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if child.view().visibility()?!=8{
                let size=child.view().measured_size()?;
                let child_end=child_start.wrapping_add(size[axis]);
                let cross_start=center.wrapping_sub(size[cross]/2);
                if layout_children {
                    let mut bounds = [0; 4];
                    bounds[axis] = child_start;
                    bounds[axis + 2] = child_end;
                    bounds[cross] = cross_start;
                    bounds[cross + 2] = cross_start.wrapping_add(size[cross]);
                    child.view().layout(bounds)?;
                }
                let scroll=if rtl{child_end.wrapping_sub(end_offset)}else{child_start.wrapping_sub(start_offset)};
                if page_scroll_value(out,index)?!=scroll{set_page_scroll_value(out,index,scroll)?;changed=true;}
                child_start=child_end.wrapping_add(gap(index,index.wrapping_add(delta)));
                if Self::java_remainder(index,panels)?==if rtl{0}else{panels.wrapping_sub(1)}{
                    child_start=child_start.wrapping_add(self.page_spacing.get());}
            }
            index=index.wrapping_add(delta);
        }
        if panels>1{for index in 0..count{
            let left=Self::leftmost_visible_page_for_index(index,panels)?;
            let adjusted=page_scroll_value(out,left)?;
            if page_scroll_value(out,index)?!=adjusted{set_page_scroll_value(out,index,adjusted)?;changed=true;}
        }}Ok(changed)
    }
    /// Original PagedView.onLayout. The local int[] is retained independently
    /// during reentrant child layout; publication occurs only at Java's field
    /// assignment, not before child.layout/getChildGap have returned normally.
    pub unsafe fn layout(&self,view:&View,host:&dyn PagedViewHost,
        gap:&dyn Fn(i32,i32)->i32)->Result<(),CallbackFailure>{
        self.is_layout_valid.set(true);
        let child_count=view.child_count()?;
        let mut scrolls=self.page_scrolls.borrow().clone();let mut changed=false;
        if !self.is_page_scrolls_initialized(view)?{
            if child_count<0{return Err(native_throwable_sdk::negative_array_size_message(
                Some(&child_count.to_string().to_utf16_vec())));}
            let mut values=Vec::new();values.try_reserve_exact(child_count as usize)
                .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            values.resize(child_count as usize,0);
            scrolls=Some(Rc::new(RefCell::new(values)));changed=true;
        }
        let scrolls=scrolls.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if host.is_workspace() {
            changed |= self.get_page_scrolls(view, &scrolls, true, host, gap)?;
        } else {
            // Recents adjusts the original layout offsets before publishing them.
            let base = Rc::new(RefCell::new(vec![0; child_count as usize]));
            self.get_page_scrolls(view, &base, true, host, gap)?;
            let mut adjusted = base.take();
            host.adjust_page_scrolls(view, &mut adjusted)?;
            if *scrolls.borrow() != adjusted {
                scrolls.replace(adjusted);
                changed = true;
            }
        }
        let retired=self.page_scrolls.replace(Some(scrolls));drop(retired);
        if child_count==0{self.on_page_scrolls_initialized()?;return Ok(());}
        let transition=native_layout_transition_client::LayoutTransition::for_view(view)?;
        if let Some(transition)=transition{
            if transition.is_running()?{
                // The original inactive Workspace templates have no running
                // entries. Active transition/listener dispatch is not replaced
                // by an immediate max-scroll update or a hard-coded false.
                return Err(crate::boundary("PagedView running LayoutTransition end listener is unpaired"));
            }
        }
        let [min, max] = host.scroll_bounds(view, self)?;
        self.min_scroll.set(min);
        self.max_scroll.set(max);
        if self.first_layout.get()&&self.current_page()>=0&&self.current_page()<child_count{
            self.update_current_page_scroll(view,host)?;self.first_layout.set(false);
        }
        if self.scroller()?.is_finished()?&&changed{
            // Preserve the left operand's real static read even for Workspace.
            if crate::utilities::Utilities::is_running_in_test_harness()?&&!host.is_workspace(){
                let next=self.next_page();
                let text=format!("{}#onLayout() -> if(mScroller.isFinished() && pageScrollChanged) -> getNextPage(): {}, getScrollForPage(getNextPage()): {}",
                    host.original_simple_class_name(),next,self.scroll_for_page(view,self.next_page())?);
                native_log_output::debug_nullable(native_log_output::MAIN,
                    Some(&"b/246283207".to_utf16_vec()),Some(&text.to_utf16_vec()))?;
            }
            self.set_current_page(view,host,self.next_page(),INVALID_PAGE)?;
        }
        self.on_page_scrolls_initialized()
    }
    fn java_remainder(value:i32,divisor:i32)->Result<i32,CallbackFailure>{
        if divisor==0{return Err(native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec())));}
        Ok(if value==i32::MIN&&divisor==-1{0}else{value%divisor})
    }
    pub fn run_on_page_scrolls_initialized(&self,view:&View,callback:PageScrollCallback)->Result<(),CallbackFailure>{
        // Original ArrayList.add increments modCount before a possible grow
        // failure, and does not publish the element on that failure.
        self.page_scroll_callbacks_mod_count.set(self.page_scroll_callbacks_mod_count.get().wrapping_add(1));
        let reserve=self.on_page_scrolls_initialized.borrow_mut().try_reserve(1);
        reserve.map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        self.on_page_scrolls_initialized.borrow_mut().push(callback);
        if self.is_page_scrolls_initialized(view)?{self.on_page_scrolls_initialized()?;}Ok(())
    }
    /// Original fail-fast list loop/clear suffix. A callback exception leaves
    /// that exact original list intact; it is not silently drained beforehand.
    pub fn on_page_scrolls_initialized(&self)->Result<(),CallbackFailure>{
        let expected=self.page_scroll_callbacks_mod_count.get();
        let mut index=0;
        while index!=self.on_page_scrolls_initialized.borrow().len(){
            if self.page_scroll_callbacks_mod_count.get()!=expected{
                return Err(native_throwable_sdk::concurrent_modification_failure());}
            let callback=self.on_page_scrolls_initialized.borrow().get(index).cloned()
                .ok_or_else(native_throwable_sdk::concurrent_modification_failure)?;
            index+=1;
            callback()?;
        }
        self.page_scroll_callbacks_mod_count.set(self.page_scroll_callbacks_mod_count.get().wrapping_add(1));
        let retired=std::mem::take(&mut*self.on_page_scrolls_initialized.borrow_mut());drop(retired);Ok(())
    }
}
fn exact(size:i32)->i32{size&0x3fff_ffff|0x4000_0000}
fn java_divide(value:i32,divisor:i32)->Result<i32,CallbackFailure>{
    if divisor==0{Err(native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec()))) }
    else{Ok(if value==i32::MIN&&divisor==-1{i32::MIN}else{value/divisor})}
}
fn page_scroll_value(values:&PageScrolls,index:i32)->Result<i32,CallbackFailure>{
    let (value,length)={let values=values.borrow();(values.get(index as usize).copied(),values.len())};
    value.ok_or_else(||array_index_failure(index,length))
}
fn set_page_scroll_value(values:&PageScrolls,index:i32,value:i32)->Result<(),CallbackFailure>{
    let failed={let mut values=values.borrow_mut();let length=values.len();
        match values.get_mut(index as usize){Some(target)=>{*target=value;None},None=>Some(length)}};
    if let Some(length)=failed{Err(array_index_failure(index,length))}else{Ok(())}
}
fn array_index_failure(index:i32,length:usize)->CallbackFailure{
    // ART common_throws.cc's actual int[] bounds message, not the public
    // ArrayIndexOutOfBoundsException(int) constructor's different text.
    native_throwable_sdk::array_index_out_of_bounds_message(
        Some(&format!("length={length}; index={index}").to_utf16_vec()))
}
fn java_bound_to_range(value:i32,lower:i32,upper:i32)->i32{
    let bounded=if value<upper{value}else{upper};
    if lower>bounded{lower}else{bounded}
}
