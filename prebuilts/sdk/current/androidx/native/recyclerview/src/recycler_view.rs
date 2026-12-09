// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original RecyclerView allocation's fields and constructor. Its Android
//! superclass remains the SAME Framework ViewGroup. This library is linked in
//! its original APP; no state/adapter/layout authority moves to Framework.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{adapter::Adapter,adapter_data_observable::{AdapterDataObserver,Observer},
    adapter_helper::AdapterHelper,child_helper::ChildHelper,default_item_animator::DefaultItemAnimator,
    gap_worker::{GapWorker,WorkerBinding},holder_list::HolderList,
    layout_manager::{LayoutHost,LayoutManagerObject},recycler::Recycler,state::State,
    view_holder::{ViewHolder,RootedHolder,FLAG_IGNORE},view_info_store::ViewInfoStore};
use native_application_abi::Reference;
use native_array_list_client::ArrayList;
use native_handler_runtime::{CallbackFailure,CallbackToken};
use native_over_scroller_client::{Interpolation, Interpolator, OverScroller};
use native_system_resources_client::{XmlParserSdkView,XmlResourceParser};
use native_view_client::{ConstructorContext,ViewResult,ViewWeak};
use once_cell::sync::OnceCell;
use std::{cell::{Cell,RefCell},ffi::c_void,rc::{Rc,Weak},sync::Arc};
mod r{include!(concat!(env!("OUT_DIR"),"/native_androidx_recyclerview_styleable.rs"));}

/// The original shared class-static interpolator belongs to this APP's one
/// RecyclerView class statics, owned by the APP image's class statics.
pub struct RecyclerViewClassFields{quintic:OnceCell<Arc<Quintic>>,compat:native_androidx_core::accessibility_delegate_compat::CompatClassFields}
impl RecyclerViewClassFields{
    pub fn new()->Self{Self{quintic:OnceCell::new(),compat:native_androidx_core::accessibility_delegate_compat::CompatClassFields::new()}}
    fn quintic(&self)->Interpolator{
        let owner = self.quintic.get_or_init(|| Arc::new(Quintic)).clone();
        Interpolator::new(owner)
    }
}
struct Quintic;
impl Interpolation for Quintic {
    fn interpolate(&self, input: f32) -> Result<f32, CallbackFailure> {
        let value = input - 1.0;
        Ok(value * value * value * value * value + 1.0)
    }
}
/// Same-image Java virtual calls of the finite actual APP subclass. They
/// borrow its complete original View result, never a Frame/private payload.
pub struct Overrides{
    pub on_scrolled:unsafe fn(&ViewResult,i32,i32)->Result<(),CallbackFailure>,
    pub on_scroll_state_changed:unsafe fn(&ViewResult,i32)->Result<(),CallbackFailure>,
    pub on_child_attached:fn(&ViewResult,&ViewResult)->Result<(),CallbackFailure>,
}
pub type ReceiverProjection = fn(&ViewResult) -> Result<Rc<RecyclerView>, CallbackFailure>;
pub(super) struct ViewRunnable{pub view:ViewWeak,pub token:CallbackToken,pub kind:i32,pub name:Vec<u16>,pub projection:ReceiverProjection}
impl ViewRunnable{
    fn new(view:ViewWeak,kind:i32,projection:ReceiverProjection)->Rc<Self>{
        let name=match kind{0=>"androidx.recyclerview.widget.RecyclerView$1",1=>"androidx.recyclerview.widget.RecyclerView$ViewFlinger",_=>"androidx.recyclerview.widget.RecyclerView$2"};
        Rc::new(Self{view,token:CallbackToken::new(),kind,name:name.to_utf16_vec(),projection})
    }
}
pub(super) struct ViewFlinger{pub scroller:OverScroller,pub runnable:Rc<ViewRunnable>}
pub(super) struct PrefetchRegistry{pub dx:Cell<i32>,pub dy:Cell<i32>,pub count:Cell<i32>,pub array:RefCell<Option<Vec<i32>>>}
impl PrefetchRegistry{
    fn new()->Self{Self{dx:Cell::new(0),dy:Cell::new(0),count:Cell::new(0),array:RefCell::new(None)}}
    pub fn clear(&self){if let Some(array)=self.array.borrow_mut().as_mut(){array.fill(-1);}self.count.set(0);}
    pub fn includes(&self,position:i32)->bool{
        let array=self.array.borrow();let Some(array)=array.as_ref()else{return false;};
        let mut index=0;while index<self.count.get()*2{if array[index as usize]==position{return true;}index+=2;}false
    }
}
pub struct RecyclerView{
    pub(super) view:ViewWeak,
    pub(super) observer:Rc<Observer>,observer_receiver:Rc<RecyclerObserver>,
    pub(super) recycler:Rc<Recycler>,pub(super) adapter_helper:RefCell<Option<Rc<AdapterHelper>>>,
    pub(super) children:RefCell<Option<Rc<ChildHelper>>>,pub(super) info_store:ViewInfoStore,
    pub(super) adapter: RefCell<Option<Rc<dyn Adapter>>>, pub(super) layout: RefCell<Option<LayoutManagerObject>>,
    pub(super) pending_saved_state:RefCell<Option<Reference>>,
    pub(super) recycler_listeners:ArrayList,pub(super) decorations:crate::item_decoration::DecorationList,
    pub(super) item_touch_listeners:ArrayList,pub(super) child_attach_listeners:RefCell<Option<ArrayList>>,
    pub(super) attached:Cell<bool>,pub(super) has_fixed_size:Cell<bool>,pub(super) enable_fast_scroller:Cell<bool>,
    pub(super) first_layout_complete:Cell<bool>,pub(super) intercept_depth:Cell<i32>,
    pub(super) layout_deferred:Cell<bool>,pub(super) layout_suppressed:Cell<bool>,pub(super) eaten_accessibility_flags:Cell<i32>,
    pub(super) adapter_update_during_measure:Cell<bool>,pub(super) dataset_changed:Cell<bool>,pub(super) dispatch_items_changed:Cell<bool>,
    pub(super) layout_counter:Cell<i32>,pub(super) dispatch_scroll_counter:Cell<i32>,
    pub(super) animator:RefCell<Option<DefaultItemAnimator>>,pub(super) scroll_state:Cell<i32>,
    pub(super) touch_slop:Cell<i32>,pub(super) min_fling:Cell<i32>,pub(super) max_fling:Cell<i32>,
    pub(super) horizontal_scroll_factor:Cell<f32>,pub(super) vertical_scroll_factor:Cell<f32>,
    pub(super) preserve_focus:Cell<bool>,pub(super) flinger:ViewFlinger,pub(super) gap_worker:RefCell<Option<WorkerBinding>>,
    pub(super) prefetch:PrefetchRegistry,pub(super) state:State,
    pub(super) scroll_listeners:RefCell<Option<Rc<crate::scroll_listener::ScrollListeners>>>,
    pub(super) items_added_removed:Cell<bool>,pub(super) items_changed:Cell<bool>,pub(super) posted_animator:Cell<bool>,
    pub(super) a11y:RefCell<Option<crate::accessibility_delegate::RecyclerAccessibility>>,
    pub(super) minmax:Cell<[i32;2]>,pub(super) nested:RefCell<Option<Rc<native_androidx_core::nested_scrolling_child_helper::NestedScrollingChildHelper>>>,
    pub(super) pending_accessibility:HolderList,pub(super) update_runnable:Rc<ViewRunnable>,pub(super) animator_runnable:Rc<ViewRunnable>,
    pub(super) last_exact_skip:Cell<bool>,pub(super) last_nonexact_width:Cell<i32>,pub(super) last_nonexact_height:Cell<i32>,
    pub(super) clip_to_padding:Cell<bool>,pub(super) physical_coefficient:Cell<f32>,
    pub(super) overrides:Overrides,
    compat_statics:native_androidx_core::accessibility_delegate_compat::CompatClassFields,
    pub(super) edge_factory:RefCell<Rc<dyn crate::edge_effect_factory::EdgeEffectFactory>>,
    pub(super) glows:RefCell<[Option<native_edge_effect_client::EdgeEffect>;4]>,
}
struct RecyclerObserver{rv:RefCell<Option<Weak<RecyclerView>>>}
// Original synchronous callback receiver borrowed with its existing Full.
// It owns no state/authority and is never stored in the RecyclerView or a queue.
// The source is a checked same-Full projection or an original independent accept.
pub(super) struct RecyclerViewSource<'a>{pub(super) owner:&'a RecyclerView,pub(super) source:&'a native_view_client::View<'a>}
impl std::ops::Deref for RecyclerViewSource<'_>{
    type Target=RecyclerView;
    fn deref(&self)->&RecyclerView{self.owner}
}
impl RecyclerViewSource<'_>{
    pub(super) unsafe fn request_layout(&self)->Result<(),CallbackFailure>{self.owner.request_layout_in_source(self.source)}
    pub(super) fn recycler_in_operation(&self)->crate::recycler::RecyclerSource<'_>{crate::recycler::RecyclerSource{owner:&self.owner.recycler,source:self.source}}
    // Copy only this accepted Full's facets through the strict existing operation.
    pub(super) fn rooted(&self)->Result<ViewResult,CallbackFailure>{self.owner.view.result_in_source(self.source)}
}

impl RecyclerView{
    pub(super) fn recycler_in_operation(&self)->&Rc<Recycler>{&self.recycler}
    /// Run after the original ViewGroup superconstructor, in original field
    /// initializer order. The caller immediately invokes finish_constructor;
    /// this prefix alone is not a usable/ready RecyclerView constructor.
    pub unsafe fn field_initializers(view:&ViewResult,context:&ConstructorContext,statics:&RecyclerViewClassFields,
        receiver_projection:ReceiverProjection,overrides:Overrides)->Result<Rc<Self>,CallbackFailure>{
        let weak=view.weak_binding()?;
        let observer_receiver=Rc::new(RecyclerObserver{rv:RefCell::new(None)});
        let observer=Observer::new(observer_receiver.clone(),weak.clone());
        let recycler=Recycler::new();
        let info_store=ViewInfoStore::new()?;
        let update_runnable=ViewRunnable::new(weak.clone(),0,receiver_projection);
        let recycler_listeners=ArrayList::new()?;
        let decorations = crate::item_decoration::DecorationList::default();
        let item_touch_listeners=ArrayList::new()?;
        let animator=DefaultItemAnimator::new()?;
        let scroller=OverScroller::new(context,Some(&statics.quintic()))?;
        let flinger=ViewFlinger{scroller,runnable:ViewRunnable::new(weak.clone(),1,receiver_projection)};
        let prefetch=PrefetchRegistry::new();let state=State::new();
        let pending_accessibility=HolderList::new();
        let animator_runnable=ViewRunnable::new(weak.clone(),2,receiver_projection);
        let edge_factory=Rc::new(crate::edge_effect_factory::DefaultEdgeEffectFactory::new(weak.clone()));
        let this=Rc::new(Self{view:weak,observer,observer_receiver,
            recycler,adapter_helper:RefCell::new(None),children:RefCell::new(None),info_store,
            adapter:RefCell::new(None),layout:RefCell::new(None),pending_saved_state:RefCell::new(None),recycler_listeners,decorations,item_touch_listeners,
            child_attach_listeners:RefCell::new(None),attached:Cell::new(false),has_fixed_size:Cell::new(false),enable_fast_scroller:Cell::new(false),
            first_layout_complete:Cell::new(false),intercept_depth:Cell::new(0),layout_deferred:Cell::new(false),layout_suppressed:Cell::new(false),
            eaten_accessibility_flags:Cell::new(0),adapter_update_during_measure:Cell::new(false),dataset_changed:Cell::new(false),dispatch_items_changed:Cell::new(false),
            layout_counter:Cell::new(0),dispatch_scroll_counter:Cell::new(0),animator:RefCell::new(Some(animator)),scroll_state:Cell::new(0),
            touch_slop:Cell::new(0),min_fling:Cell::new(0),max_fling:Cell::new(0),horizontal_scroll_factor:Cell::new(f32::from_bits(1)),
            vertical_scroll_factor:Cell::new(f32::from_bits(1)),preserve_focus:Cell::new(true),flinger,gap_worker:RefCell::new(None),prefetch,state,
            scroll_listeners:RefCell::new(None),items_added_removed:Cell::new(false),items_changed:Cell::new(false),posted_animator:Cell::new(false),
            a11y:RefCell::new(None),minmax:Cell::new([0;2]),nested:RefCell::new(None),pending_accessibility,update_runnable,animator_runnable,
            last_exact_skip:Cell::new(false),last_nonexact_width:Cell::new(0),last_nonexact_height:Cell::new(0),clip_to_padding:Cell::new(false),
            physical_coefficient:Cell::new(0.0),overrides,compat_statics:statics.compat.clone(),
            edge_factory:RefCell::new(edge_factory),glows:RefCell::new([None,None,None,None])});
        *this.observer_receiver.rv.borrow_mut()=Some(Rc::downgrade(&this));
        let host:Rc<dyn crate::recycler::Host>=this.clone();this.recycler.bind_host(Rc::downgrade(&host));drop(host);
        Ok(this)
    }
    /// Original operation under the same already accepted actual receiver.
    /// # Safety
    /// source is this RV's complete MAIN Full, held through callbacks/CF/RETURN;
    /// it is never a finite field loan or another View's source.
    pub unsafe fn finish_constructor(self:&Rc<Self>,context:&ConstructorContext,attrs:Option<&XmlParserSdkView>,style:i32,source:&native_view_client::View)->Result<(),CallbackFailure>{
        let original=self.view.result_in_source(source)?;let view=original.view();
        view.set_scroll_container(true)?;view.set_focusable_in_touch_mode(true)?;
        let configuration=native_view_configuration_client::ViewConfiguration::get(context)?;
        self.touch_slop.set(configuration.scaled_touch_slop()?);
        self.horizontal_scroll_factor.set(configuration.scaled_horizontal_scroll_factor()?);
        self.vertical_scroll_factor.set(configuration.scaled_vertical_scroll_factor()?);
        self.min_fling.set(configuration.scaled_minimum_fling_velocity()?);
        self.max_fling.set(configuration.scaled_maximum_fling_velocity()?);
        let resources=context.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let ppi=resources.display_metrics()?.density()*160.0;
        self.physical_coefficient.set(9.80665*39.37*ppi*0.84);
        view.set_will_not_draw(view.over_scroll_mode()?==2)?;
        self.animator.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_listener_assigned(true);
        let old=self.adapter_helper.replace(Some(Rc::new(AdapterHelper::new()?)));drop(old);
        let old=self.children.replace(Some(Rc::new(ChildHelper::new())));drop(old);
        if view.important_for_autofill()?==0{view.set_important_for_autofill(8)?;}
        if view.important_for_accessibility()?==0{view.set_important_for_accessibility(1)?;}
        // getContext is the original same View Context virtual call, not the
        // constructor argument reused in its place or a current Application.
        let manager=view.context()?.accessibility_manager()?;
        let accessibility=crate::accessibility_delegate::RecyclerAccessibility::new(&original,manager,&self.compat_statics)?;
        accessibility.install(view)?;let old=self.a11y.replace(Some(accessibility));drop(old);
        let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut parser=attrs.map(|value|XmlResourceParser::from_sdk_view(value.clone())
            .map_err(|_|boundary("same XML parser cohort required"))).transpose()?;
        let mut array=match parser.as_mut(){Some(parser)=>theme.obtain_styled_attributes_xml_classified(parser,&r::RECYCLERVIEW,style as u32,0)?,
            None=>theme.obtain_styled_attributes_null_classified(&r::RECYCLERVIEW,style as u32,0)?};
        view.save_attribute_data_for_styleable()?;
        let manager_name=array.get_string_units_classified(r::RECYCLERVIEW_LAYOUTMANAGER)?;
        let descendant=array.get_int(r::RECYCLERVIEW_ANDROID_DESCENDANTFOCUSABILITY,-1)?;
        if descendant==-1{view.set_descendant_focusability(0x0004_0000)?;}
        self.clip_to_padding.set(array.get_boolean_classified(r::RECYCLERVIEW_ANDROID_CLIPTOPADDING,true)?);
        self.enable_fast_scroller.set(array.get_boolean_classified(r::RECYCLERVIEW_FASTSCROLLENABLED,false)?);
        if self.enable_fast_scroller.get(){return Err(boundary("positive AndroidX XML fastScrollEnabled requires its original drawables/FastScroller"));}
        array.recycle_classified()?;
        if manager_name.as_ref().map_or(false,|name|!name.is_empty()){
            return Err(boundary("positive XML layoutManager constructor has no first AllApps XML selector"));}
        let mut nested=match parser.as_mut(){Some(parser)=>theme.obtain_styled_attributes_xml_classified(parser,&r::NESTED_SCROLLING_ATTRS,style as u32,0)?,
            None=>theme.obtain_styled_attributes_null_classified(&r::NESTED_SCROLLING_ATTRS,style as u32,0)?};
        view.save_attribute_data_for_styleable()?;
        let enabled=nested.get_boolean_classified(0,true)?;nested.recycle_classified()?;
        self.set_nested_scrolling_enabled(enabled)?;
        native_androidx_poolingcontainer::set_pooling_container(original.view(),true)?;Ok(())
    }
    pub fn rooted(&self)->Result<ViewResult,CallbackFailure>{self.view.rooted()}
    /// Returns the original Adapter. Each read retains the selected allocation
    /// across callbacks and releases the field borrow before invoking one.
    pub fn adapter(&self) -> Option<Rc<dyn Adapter>> {
        self.adapter.borrow().clone()
    }
    pub(crate) fn adapter_has_stable_ids(&self) -> Option<bool> {
        self.adapter().map(|adapter| adapter.fields().has_stable_ids())
    }
    pub(crate) fn has_adapter(&self)->bool{self.adapter.borrow().is_some()}
    pub fn layout_manager(&self)->Option<LayoutManagerObject>{self.layout.borrow().clone()}
    pub(super) fn helper(&self)->Result<Rc<AdapterHelper>,CallbackFailure>{self.adapter_helper.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    pub(super) fn child_helper(&self)->Result<Rc<ChildHelper>,CallbackFailure>{self.children.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    pub fn is_computing_layout(&self)->bool{self.layout_counter.get()>0}
    pub fn set_has_fixed_size(&self,value:bool){self.has_fixed_size.set(value);}
    /// Original operation under the same already accepted actual receiver.
    /// # Safety
    /// source is this RV's complete MAIN Full, held through callbacks/CF/RETURN;
    /// it is never a finite field loan or another View's source.
    pub unsafe fn on_attached_to_window_in_source(&self,source:&native_view_client::View)->Result<(),CallbackFailure>{
        let original=self.view.result_in_source(source)?;original.view().on_attached_to_window_super()?;
        self.layout_counter.set(0);self.attached.set(true);
        self.first_layout_complete.set(self.first_layout_complete.get()&&!original.view().is_layout_requested()?);
        crate::recycler::RecyclerSource{owner:&self.recycler,source:original.view()}.on_attached_to_window()?;
        if let Some(layout)=self.layout_manager(){layout.value.fields().attached.set(true);layout.value.on_attached_to_window(&original)?;}
        self.posted_animator.set(false);
        GapWorker::attach(&original, |value| {
            let old=self.gap_worker.replace(value);drop(old);
        },||{
            let display=original.view().display()?;let mut refresh=60.0_f32;
            if !original.view().is_in_edit_mode()?{if let Some(display)=display{let rate=display.refresh_rate()?;if rate>=30.0{refresh=rate;}}}
            Ok((1_000_000_000_f32/refresh) as i64)
        })
    }
    /// Original operation under the same already accepted actual receiver.
    /// # Safety
    /// source is this RV's complete MAIN Full, held through callbacks/CF/RETURN;
    /// it is never a finite field loan or another View's source.
    pub unsafe fn on_detached_from_window_in_source(&self,source:&native_view_client::View)->Result<(),CallbackFailure>{
        let original=self.view.result_in_source(source)?;let receiver=RecyclerViewSource{owner:self,source:original.view()};
        original.view().on_detached_from_window_super()?;
        // No view/field RefCell loan spans animator/APP/source callbacks.
        if let Some(animator)=self.animator.borrow().as_ref(){animator.end_animations()?;}
        receiver.stop_scroll()?;self.attached.set(false);
        if let Some(layout)=self.layout_manager(){layout.value.fields().attached.set(false);layout.value.on_detached_from_window(&receiver)?;}
        self.pending_accessibility.clear();
        original.view().remove_local_callbacks(self.animator_runnable.clone(), self.animator_runnable.token)?;
        self.info_store.on_detach()?;receiver.recycler_in_operation().on_detached_from_window()?;
        native_androidx_poolingcontainer::call_on_release_for_children(original.view())?;
        let worker=self.gap_worker.borrow().clone();
        if let Some(worker)=worker{
            worker.remove(&original)?;
            let old=self.gap_worker.replace(None);drop(old);
        }Ok(())
    }
}
impl RecyclerObserver{fn original(&self)->Result<Rc<RecyclerView>,CallbackFailure>{self.rv.borrow().as_ref().and_then(Weak::upgrade)
    .ok_or_else(||boundary("same Observer-enclosing RecyclerView root required"))}}
impl AdapterDataObserver for RecyclerObserver{
    fn class_name(&self)->&'static str{"androidx.recyclerview.widget.RecyclerView$RecyclerViewDataObserver"}
    fn on_changed(&self)->Result<(),CallbackFailure>{unsafe{let rv=self.original()?;rv.assert_not_in_layout_or_scroll()?;
        rv.state.structure_changed.set(true);rv.process_dataset_completely_changed(true)?;
        if !rv.helper()?.has_pending_updates(){rv.request_layout()?;}Ok(())}}
    fn on_item_range_changed(&self,start:i32,count:i32)->Result<(),CallbackFailure>{unsafe{let rv=self.original()?;rv.assert_not_in_layout_or_scroll()?;
        if rv.helper()?.on_item_range_changed(start,count)?{rv.trigger_update_processor()?;}Ok(())}}
    fn on_item_range_inserted(&self,start:i32,count:i32)->Result<(),CallbackFailure>{unsafe{let rv=self.original()?;rv.assert_not_in_layout_or_scroll()?;
        if rv.helper()?.on_item_range_inserted(start,count)?{rv.trigger_update_processor()?;}Ok(())}}
    fn on_item_range_removed(&self,start:i32,count:i32)->Result<(),CallbackFailure>{unsafe{let rv=self.original()?;rv.assert_not_in_layout_or_scroll()?;
        if rv.helper()?.on_item_range_removed(start,count)?{rv.trigger_update_processor()?;}Ok(())}}
    fn on_item_range_moved(&self,from:i32,to:i32,count:i32)->Result<(),CallbackFailure>{unsafe{let rv=self.original()?;rv.assert_not_in_layout_or_scroll()?;
        if rv.helper()?.on_item_range_moved(from,to,count)?{rv.trigger_update_processor()?;}Ok(())}}
    fn on_state_restoration_policy_changed(&self)->Result<(),CallbackFailure>{
        unsafe{let rv=self.original()?;
            if rv.pending_saved_state.borrow().is_none(){return Ok(());}
            let adapter=rv.adapter().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if adapter.fields().can_restore_state(||adapter.item_count())?{rv.request_layout()?;}Ok(())}
    }
}
pub(super) fn boundary(message:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,message))}
