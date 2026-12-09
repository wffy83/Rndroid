// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AllAppsRecyclerView/FastScrollRecyclerView over the SAME AndroidX
//! RecyclerView and Framework ViewGroup. No APP-side replacement hierarchy.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::alphabetical_apps_list::AlphabeticalAppsList;
use crate::views::recycler_view_fast_scroller::RecyclerViewFastScroller;
use crate::{launcher::Launcher,views::declared_view::DeclaredClass};
use native_androidx_recyclerview::recycler_view::{RecyclerView,Overrides};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use native_view_client::{ConstructorContext,LayoutParams,OwnedView,View,ViewCallback,ViewCallbacks,ViewClass,ViewMember,ViewOverrides,ViewResult,ViewWeak};
use once_cell::sync::OnceCell;
use std::{cell::{Cell,RefCell},rc::{Rc,Weak}};

pub struct AllAppsRecyclerClassFields{debug_latency:OnceCell<bool>}
impl AllAppsRecyclerClassFields{
    pub fn new()->Self{Self{debug_latency:OnceCell::new()}}
    fn initialize(&self)->Result<bool,CallbackFailure>{self.debug_latency.get_or_try_init(||{
        crate::utilities::Utilities::get()?;Ok::<bool,CallbackFailure>(native_log_output::is_loggable("SearchLogging",2))}).copied()}
}
pub struct AllAppsRecyclerView{pub(crate) base:RecyclerFields}
pub trait ChildAttachedConsumer{fn accept(&self,child:&ViewResult)->Result<(),CallbackFailure>;}
pub struct SearchRecyclerView{pub(crate) base:RecyclerFields,child_attached_consumer:RefCell<Option<Rc<dyn ChildAttachedConsumer>>>}
pub(crate) static ALL_APPS_CLASS: ViewClass<AllAppsRecyclerView> = ViewClass::new();
pub(crate) static SEARCH_CLASS: ViewClass<SearchRecyclerView> = ViewClass::new();

impl DeclaredClass for AllAppsRecyclerView {
    const NAME: &'static str = "com.android.launcher3.allapps.AllAppsRecyclerView";
    const VIEW_CLASS: &'static ViewClass<Self> = &ALL_APPS_CLASS;
}
impl DeclaredClass for SearchRecyclerView {
    const NAME: &'static str = "com.android.launcher3.allapps.SearchRecyclerView";
    const VIEW_CLASS: &'static ViewClass<Self> = &SEARCH_CLASS;
}
#[derive(Clone)]
pub(super) enum RecyclerMember {
    Apps(ViewMember<AllAppsRecyclerView>),
    Search(ViewMember<SearchRecyclerView>),
}

impl RecyclerMember {
    pub(super) fn rooted(&self) -> Result<ViewResult, CallbackFailure> {
        match self {
            Self::Apps(member) => member.rooted(),
            Self::Search(member) => member.rooted(),
        }
    }

    pub(super) fn with_fields<R>(&self, source: &View,
        call: impl FnOnce(&RecyclerFields, &ViewResult) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        match self {
            Self::Apps(member) => {
                let view = member.acquire(&source.owner())?;
                call(&view.fields().base, view.result())
            }
            Self::Search(member) => {
                let view = member.acquire(&source.owner())?;
                call(&view.fields().base, view.result())
            }
        }
    }

    pub(super) fn is_same_object(&self, view: &ViewResult) -> bool {
        match self {
            Self::Apps(member) => member.is_same_object(view.member()),
            Self::Search(member) => member.is_same_object(view.member()),
        }
    }
}

/// The two original RecyclerView subclasses share their inherited implementation.
trait RecyclerClass:DeclaredClass{const SEARCH:bool;fn base(&self)->&RecyclerFields;fn zeros(activity:Weak<Launcher>)->Self;}
impl RecyclerClass for AllAppsRecyclerView{const SEARCH:bool=false;fn base(&self)->&RecyclerFields{&self.base}
    fn zeros(activity:Weak<Launcher>)->Self{Self{base:RecyclerFields::zeros(activity)}}}
impl RecyclerClass for SearchRecyclerView{const SEARCH:bool=true;fn base(&self)->&RecyclerFields{&self.base}
    fn zeros(activity:Weak<Launcher>)->Self{Self{base:RecyclerFields::zeros(activity),child_attached_consumer:RefCell::new(None)}}}
struct FastScrollHelper{rv:ViewWeak,target_position:Cell<i32>,last_selected:RefCell<Option<Rc<native_androidx_recyclerview::view_holder::ViewHolder>>>}
pub(crate) struct RecyclerFields{
    activity:Weak<Launcher>,view:RefCell<Option<ViewWeak>>,recycler:RefCell<Option<Rc<RecyclerView>>>,
    apps:RefCell<Option<Rc<AlphabeticalAppsList>>>,
    scrollbar: RefCell<Option<ViewMember<RecyclerViewFastScroller>>>,
    num_apps_per_row:Cell<i32>,helper:RefCell<Option<FastScrollHelper>>,cumulative_scroll:Cell<i32>,debug_latency:Cell<bool>,
}
impl RecyclerFields{
    pub(crate) fn on_fast_scroll_completed(&self) -> Result<(), CallbackFailure> {
        let helper = self.helper.borrow();
        let helper = helper.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        helper.target_position.set(-1);
        if helper.last_selected.borrow().is_some() {
            return Err(crate::boundary("All Apps fast scroll selected item View activation"));
        }
        Ok(())
    }
    pub(crate) fn original_view_field(&self)->Result<ViewWeak,CallbackFailure>{self.view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn zeros(activity:Weak<Launcher>)->Self{Self{activity,view:RefCell::new(None),recycler:RefCell::new(None),apps:RefCell::new(None),
        scrollbar:RefCell::new(None),num_apps_per_row:Cell::new(0),helper:RefCell::new(None),cumulative_scroll:Cell::new(0),debug_latency:Cell::new(false)}}
    pub(crate) fn original(&self) -> Result<ViewResult, CallbackFailure> {
        let view = self.view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        view.rooted()
    }
    pub(crate) fn recycler(&self)->Result<Rc<RecyclerView>,CallbackFailure>{self.recycler.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn activity_in_source(&self,source:&View)->Result<Rc<Launcher>,CallbackFailure>{
        let context=source.context()?;crate::views::activity_context::lookup_launcher(Some(&context),&self.activity)
    }
    /// Own the actual List data directly; old data retires after the borrow.
    pub(crate) fn set_apps(&self,value:Rc<AlphabeticalAppsList>)->Result<(),CallbackFailure>{
        let old=self.apps.replace(Some(value));drop(old);Ok(())
    }
    pub(crate) fn update_pool_size(&self, search: bool, source: &View)
        -> Result<(), CallbackFailure> {
        use super::adapter_item::{VIEW_TYPE_ALL_APPS_DIVIDER, VIEW_TYPE_EMPTY_SEARCH, VIEW_TYPE_ICON};
        if search {
            return self.recycler()?.recycled_view_pool_in_source(source)?
                .set_max_recycled_views(VIEW_TYPE_ICON, self.num_apps_per_row.get());
        }
        let profile = self.activity_in_source(source)?.device_profile()?;
        let pool = self.recycler()?.recycled_view_pool_in_source(source)?;
        let icon_size = profile.layout().all_apps_icon_size_px;
        // Java performs integer division before applying Math.ceil.
        if icon_size == 0 {
            return Err(native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec())));
        }
        let rows = native_java_math_sdk::ceil(profile.available_height_px.wrapping_div(icon_size) as f64) as i32;
        pool.set_max_recycled_views(VIEW_TYPE_EMPTY_SEARCH, 1)?;
        pool.set_max_recycled_views(VIEW_TYPE_ALL_APPS_DIVIDER, 1)?;
        pool.set_max_recycled_views(VIEW_TYPE_ICON, rows.wrapping_mul(self.num_apps_per_row.get().wrapping_add(1)))
    }
    fn adapter_items(&self)->Option<super::adapter_item::AdapterItems>{self.apps.borrow().as_ref().map(|apps|apps.adapter_items())}
    pub(crate) fn scrollbar(&self) -> Option<ViewMember<RecyclerViewFastScroller>> {
        self.scrollbar.borrow().clone()
    }
    pub(crate) fn scroll_bar_top(&self,source:&View)->Result<i32,CallbackFailure>{
        let supports_search = self.activity_in_source(source)?.apps_view()?.acquire(&source.owner())?
            .fields().is_search_supported();
        if supports_search{source.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .dimension_offset(crate::r::DIMEN_ALL_APPS_HEADER_TOP_PADDING).map_err(|error|error.into_callback_failure())}else{Ok(0)}
    }
    pub(crate) fn scroll_bar_margin_bottom(&self,source:&View)->Result<i32,CallbackFailure>{
        if source.root_window_insets()?.is_none(){return Ok(0);}
        let insets=native_context_sdk::WindowInsets::from_root_view(source)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        insets.system_window_inset_bottom()
            .map_err(native_context_sdk::Error::into_callback_failure)
    }
    /// Original direct mScrollbar read. Only scalar/unit results may escape
    /// this actual RV's synchronous use of the selected owned scrollbar.
    fn with_scrollbar<R>(&self, source: &View,
        call: impl FnOnce(&RecyclerViewFastScroller, &View) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        let bar = self.scrollbar().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bar = bar.acquire(&source.owner())?;
        call(bar.fields(), bar.view())
    }
    pub(crate) fn scrollbar_track_height(&self,source:&View)->Result<i32,CallbackFailure>{
        let height=self.with_scrollbar(source, |_,view|Ok(view.geometry()?[1]))?;
        Ok(height.wrapping_sub(self.scroll_bar_top(source)?).wrapping_sub(self.scroll_bar_margin_bottom(source)?))
    }
    fn available_scrollbar_height(&self,source:&View)->Result<i32,CallbackFailure>{
        let track=self.scrollbar_track_height(source)?;
        Ok(track.wrapping_sub(self.with_scrollbar(source, |bar,_|Ok(bar.thumb_height()))?))
    }
    pub(super) fn bind_fast_scrollbar(&self, bar: &OwnedView<RecyclerViewFastScroller>, receiver: &ViewResult)
        -> Result<(), CallbackFailure> {
        drop(self.scrollbar.replace(Some(bar.member())));
        bar.fields().set_recycler_view(Some(receiver))?;
        self.on_update_scrollbar(0, receiver.view())
    }
    pub(crate) fn scroll_to_top(&self,source:&View)->Result<(),CallbackFailure>{
        if self.scrollbar.borrow().is_some(){self.with_scrollbar(source, |bar,_|{bar.reattach_thumb_to_scroll();Ok(())})?;}
        self.recycler()?.scroll_to_position_in_source(0, source)
    }
    pub(crate) fn on_update_scrollbar(&self,dy:i32,source:&View)->Result<(),CallbackFailure>{
        let Some(items)=self.adapter_items()else{return Ok(());};
        let empty=items.borrow().is_empty();
        if empty||self.num_apps_per_row.get()==0||source.child_count()?==0{return self.set_thumb(source, -1);}
        let scroll_y=self.recycler()?.compute_vertical_scroll_offset_in_source(source)?;if scroll_y<0{return self.set_thumb(source, -1);}
        let available_bar=self.available_scrollbar_height(source)?;
        let measured_height=source.measured_size()?[1];let geometry=source.geometry()?;
        let first_page=measured_height.wrapping_sub(geometry[3]).wrapping_sub(geometry[5]);
        let available_scroll=0.max(self.recycler()?.compute_vertical_scroll_range_in_source(source)?.wrapping_sub(first_page));
        if available_scroll<=0{return self.set_thumb(source, -1);}
        if self.with_scrollbar(source, |bar,_|Ok(bar.is_thumb_detached()))?{
            if !self.with_scrollbar(source, |bar,_|Ok(bar.is_dragging_thumb()))?{
                let scrollbar_y=(scroll_y as f32/available_scroll as f32*available_bar as f32)as i32;
                let mut thumb_y=self.with_scrollbar(source, |bar,_|Ok(bar.thumb_offset_y()))?;let difference=scrollbar_y.wrapping_sub(thumb_y);
                if difference.wrapping_mul(dy)as f32>0.0{
                    if dy<0{let offset=(dy.wrapping_mul(thumb_y)as f32/scrollbar_y as f32)as i32;thumb_y=thumb_y.wrapping_add(offset.max(difference));}
                    else{let offset=(dy.wrapping_mul(available_bar.wrapping_sub(thumb_y))as f32/available_bar.wrapping_sub(scrollbar_y)as f32)as i32;thumb_y=thumb_y.wrapping_add(offset.min(difference));}
                    thumb_y=0.max(available_bar.min(thumb_y));self.set_thumb(source, thumb_y)?;
                    if scrollbar_y==thumb_y{self.with_scrollbar(source, |bar,_|{bar.reattach_thumb_to_scroll();Ok(())})?;}
                }else{self.set_thumb(source, thumb_y)?;}
            }
            Ok(())
        }else{let available_bar=self.available_scrollbar_height(source)?;
            self.set_thumb(source, (scroll_y as f32/available_scroll as f32*available_bar as f32)as i32)}
    }
    fn set_thumb(&self, source: &View, y: i32)->Result<(),CallbackFailure>{
        self.with_scrollbar(source, |bar,view|bar.set_thumb_offset_y(y,view))}
}
impl AllAppsRecyclerView{
    pub unsafe fn construct(context:&ConstructorContext,attrs:Option<&XmlParserSdkView>,style:i32,activity:Weak<Launcher>)->Result<ViewResult,CallbackFailure>{
        unsafe { construct::<Self>(context,attrs,style,activity) }
    }
    pub fn recycler(&self)->Result<Rc<RecyclerView>,CallbackFailure>{self.base.recycler()}
    pub fn set_apps(&self,value:Rc<AlphabeticalAppsList>)->Result<(),CallbackFailure>{self.base.set_apps(value)}
}
impl SearchRecyclerView{
    pub unsafe fn construct(context:&ConstructorContext,attrs:Option<&XmlParserSdkView>,style:i32,activity:Weak<Launcher>)->Result<ViewResult,CallbackFailure>{
        unsafe { construct::<Self>(context,attrs,style,activity) }
    }
    pub fn recycler(&self)->Result<Rc<RecyclerView>,CallbackFailure>{self.base.recycler()}
    pub fn set_apps(&self,value:Rc<AlphabeticalAppsList>)->Result<(),CallbackFailure>{self.base.set_apps(value)}
}
unsafe fn construct<T:RecyclerClass>(context:&ConstructorContext,attrs:Option<&XmlParserSdkView>,style:i32,activity:Weak<Launcher>)->Result<ViewResult,CallbackFailure>{
    let statics=crate::image::class_fields()?;let debug_latency=statics.all_apps_recycler_fields.initialize()?;
    let class = T::VIEW_CLASS;
    let declaration = class.declare::<RecyclerCallbacks>(T::zeros(activity), T::NAME)
        .with_overlapping_rendering(false);
    let original = View::new_group_subclass(context, attrs, style as u32, &T::NAME.to_utf16_vec(), declaration)?;
    let declared = class.borrow(&original)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    let base = declared.fields().base();
    let old = base.view.replace(Some(original.weak_binding()?));
    drop(old);
    let recycler=unsafe { RecyclerView::field_initializers(&original,context,&statics.recycler_view_fields,project_recycler,
        Overrides{on_scrolled,on_scroll_state_changed,on_child_attached}) }?;
    let old=base.recycler.replace(Some(recycler.clone()));drop(old);
    unsafe { recycler.finish_constructor(context,attrs,style,original.view()) }?;
    // The AllApps subclass's own initializers/constructor follow its complete
    // RecyclerView super, before SearchRecyclerView's empty constructor body.
    base.debug_latency.set(debug_latency);
    let activity=base.activity.upgrade().ok_or_else(||crate::boundary("same AllApps constructor Activity issuer required"))?;
    let idp=statics.invariant_device_profile(activity.application_context())?;
    base.num_apps_per_row.set(idp.fields().num_columns);
    let old=base.helper.replace(Some(FastScrollHelper{rv:original.weak_binding()?,target_position:Cell::new(-1),last_selected:RefCell::new(None)}));drop(old);
    Ok(original)
}
fn project_recycler(view: &ViewResult) -> Result<Rc<RecyclerView>, CallbackFailure> {
    with_base(view, RecyclerFields::recycler)
}

pub(crate) fn with_base<T>(view: &ViewResult, call: impl FnOnce(&RecyclerFields) -> Result<T, CallbackFailure>)
    -> Result<T, CallbackFailure> {
    if let Some(typed) = ALL_APPS_CLASS.borrow(view)? {
        return call(&typed.fields().base);
    }
    if let Some(typed) = SEARCH_CLASS.borrow(view)? {
        return call(&typed.fields().base);
    }
    Err(crate::boundary("same original AllApps/Search declaring class required"))
}

fn on_scrolled(view:&ViewResult,_dx:i32,dy:i32)->Result<(),CallbackFailure>{with_base(view,|base|{base.cumulative_scroll.set(base.cumulative_scroll.get().wrapping_add(dy));Ok(())})}
fn on_scroll_state_changed(_view:&ViewResult,_state:i32)->Result<(),CallbackFailure>{
    Err(crate::boundary("positive AllApps scroll-state change/test/JankMonitor logging is outside first idle layout"))
}
fn on_child_attached(view: &ViewResult, child: &ViewResult) -> Result<(), CallbackFailure> {
    if let Some(typed) = SEARCH_CLASS.borrow(view)? {
        let consumer = typed.fields().child_attached_consumer.borrow().clone();
        if let Some(consumer) = consumer {
            consumer.accept(child)?;
        }
    } else if ALL_APPS_CLASS.borrow(view)?.is_none() {
        return Err(crate::boundary("same original Recycler subclass required"));
    }
    Ok(())
}

struct RecyclerCallbacks;

impl<T: RecyclerClass> ViewOverrides<T> for RecyclerCallbacks {
    const CALLBACKS: ViewCallbacks<T> = ViewCallbacks {
        on_measure: Some(measure::<T>),
        on_layout: Some(layout::<T>),
        request_child_rectangle_on_screen: Some(|_, _, _, _| Err(
            crate::boundary("requestChildRectangleOnScreen scroll-to-child override"))),
        on_size_changed: Some(|entry, _, _, _, _| {
            entry.fields().base().update_pool_size(T::SEARCH, entry.view())
        }),
        on_draw: Some(draw::<T>),
        compute_horizontal_scroll_range: Some(|entry| scroll_metric(entry, |recycler, source| unsafe { recycler.compute_horizontal_scroll_range_in_source(source) })),
        compute_horizontal_scroll_offset: Some(|entry| scroll_metric(entry, |recycler, source| unsafe { recycler.compute_horizontal_scroll_offset_in_source(source) })),
        compute_horizontal_scroll_extent: Some(|entry| scroll_metric(entry, |recycler, source| unsafe { recycler.compute_horizontal_scroll_extent_in_source(source) })),
        compute_vertical_scroll_range: Some(|entry| scroll_metric(entry, RecyclerView::compute_vertical_scroll_range_in_source)),
        compute_vertical_scroll_offset: Some(|entry| scroll_metric(entry, RecyclerView::compute_vertical_scroll_offset_in_source)),
        compute_vertical_scroll_extent: Some(|entry| scroll_metric(entry, |recycler, source| unsafe { recycler.compute_vertical_scroll_extent_in_source(source) })),
        on_attached_to_window: Some(|entry| unsafe {
            entry.fields().base().recycler()?.on_attached_to_window_in_source(entry.view())
        }),
        on_detached_from_window: Some(|entry| unsafe {
            entry.fields().base().recycler()?.on_detached_from_window_in_source(entry.view())
        }),
        request_layout: Some(request_layout::<T>),
        generate_layout_params: Some(params_xml::<T>),
        check_layout_params: Some(|entry, params| entry.fields().base().recycler()?.check_layout_params(params)),
        copy_layout_params: Some(|entry, params| entry.fields().base().recycler()?.generate_layout_params(params)),
        generate_default_layout_params: Some(|entry| {
            entry.fields().base().recycler()?.generate_default_layout_params().map(Some)
        }),
        ..ViewCallbacks::INHERITED
    };
}

fn scroll_metric<T: RecyclerClass>(entry: ViewCallback<'_, T>,
    metric: impl FnOnce(&RecyclerView, &View) -> Result<i32, CallbackFailure>) -> Result<i32, CallbackFailure> {
    let recycler = entry.fields().base().recycler.borrow().clone();
    // The original layout manager is null until the RecyclerView initializers.
    match recycler {
        Some(recycler) => metric(&recycler, entry.view()),
        None => Ok(0),
    }
}

fn measure<T: RecyclerClass>(entry: ViewCallback<'_, T>, width: i32, height: i32) -> Result<(), CallbackFailure> {
    unsafe { entry.fields().base().recycler()?.on_measure_in_source(width, height, entry.view()) }
}

fn layout<T: RecyclerClass>(entry: ViewCallback<'_, T>, _changed: bool,
    _left: i32, _top: i32, _right: i32, _bottom: i32) -> Result<(), CallbackFailure> {
    unsafe { entry.fields().base().recycler()?.on_layout_in_source(entry.view()) }
}

fn draw<T: RecyclerClass>(entry: ViewCallback<'_, T>, canvas: &native_canvas_sdk::Canvas) -> Result<(), CallbackFailure> {
    let base = entry.fields().base();
    if base.debug_latency.get() {
        let time = native_system_time_client::current_time_millis();
        let name = T::NAME.rsplit('.').next().unwrap_or(T::NAME);
        native_log_output::debug_nullable(native_log_output::MAIN, Some(&"SearchLogging".to_utf16_vec()),
            Some(&format!("{name} onDraw; time stamp = {time}").to_utf16_vec()))?;
    }
    unsafe { base.recycler()?.on_draw_in_source(canvas, entry.view()) }
}

fn request_layout<T: RecyclerClass>(entry: ViewCallback<'_, T>) -> Result<(), CallbackFailure> {
    let recycler = entry.fields().base().recycler.borrow().clone();
    match recycler {
        Some(recycler) => unsafe { recycler.request_layout_in_source(entry.view()) },
        None => entry.view().request_layout_super(),
    }
}

fn params_xml<T: RecyclerClass>(entry: ViewCallback<'_, T>, _: Option<&ConstructorContext>,
    attrs: Option<&XmlParserSdkView>) -> Result<LayoutParams, CallbackFailure> {
    let attrs = attrs.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    entry.fields().base().recycler()?.generate_layout_params_xml_in_source(attrs, entry.view())
}
