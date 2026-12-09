// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original floating header/rows, clips and strong PluginListener registration.
//! Fields own physical View data; listeners and row parent links point back weakly.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{all_apps_recycler_view::{self, RecyclerMember}, floating_header_row::{FloatingHeaderRow, Rows}};
use crate::{launcher::Launcher,views::{declared_view::DeclaredClass,declared_view::cast_declared_view}};
use native_handler_runtime::CallbackFailure;
use native_value_animator_client::{ValueAnimator, ValueUpdateAction, ValueUpdateListener};
use native_view_client::{ViewCallbacks, ViewClass, ViewOverrides};
use native_view_client::{ConstructorContext,View,ViewResult,ViewMember,ViewWeak};
use native_system_resources_client::XmlParserSdkView;
use native_androidx_recyclerview::scroll_listener::{Listener,OnScrollListener};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak},sync::{Arc,Weak as SendWeak}};

pub struct FloatingHeaderView{
    activity:Weak<Launcher>,view:RefCell<Option<ViewWeak<Self>>>,
    rv_clip:RefCell<Option<Rc<native_rect_client::Rect>>>,header_clip:RefCell<Option<Rc<native_rect_client::Rect>>>,
    animator:RefCell<Option<native_value_animator_client::ValueAnimator>>,temp_offset:Cell<[i32;2]>,
    on_scroll:RefCell<Option<Rc<Listener>>>,
    // Actual listener/row lists remain. Positive AllAppsRow/PluginHeaderRow
    // callbacks have no Native provider yet; no empty Object map models them.
    plugin_listener:RefCell<SendWeak<super::header_plugin_listener::HeaderPluginListener>>,
    tabs_padding_top:Cell<i32>,tabs_padding_bottom:Cell<i32>,tab_layout:RefCell<Option<ViewMember>>,
    main_rv: RefCell<Option<RecyclerMember>>,
    work_rv: RefCell<Option<RecyclerMember>>,
    search_rv: RefCell<Option<RecyclerMember>>,
    current_rv: RefCell<Option<RecyclerMember>>,
    snapped:Cell<i32>,translation:Cell<i32>,forward_to_recycler:Cell<bool>,tabs_hidden:Cell<bool>,max_translation:Cell<i32>,
    collapsed:Cell<bool>,rows_collapsed:Cell<bool>,floating_rows_height:Cell<i32>,fixed_rows:RefCell<Rows>,all_rows:RefCell<Rows>,
}
pub(crate) static CLASS: ViewClass<FloatingHeaderView> = ViewClass::new();

impl DeclaredClass for FloatingHeaderView{
    const NAME:&'static str="com.android.launcher3.allapps.FloatingHeaderView";    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}

impl FloatingHeaderView {
    unsafe fn set_insets(&self,view:&View,_insets:[i32;4])->Result<(),CallbackFailure>{
        let context=view.context()?;let padding=crate::views::activity_context::lookup_launcher(Some(&context),&self.activity)?.device_profile()?.layout().all_apps_left_right_padding;
        let old=view.geometry()?;view.set_padding([padding,old[3],padding,old[5]])
    }

    pub unsafe fn construct(context:&ConstructorContext,attrs:Option<&XmlParserSdkView>,activity:Weak<Launcher>)->Result<ViewResult,CallbackFailure>{
        let empty=Rc::new(Vec::new());let fields=Self{activity,view:RefCell::new(None),rv_clip:RefCell::new(None),header_clip:RefCell::new(None),
            animator:RefCell::new(None),temp_offset:Cell::new([0;2]),on_scroll:RefCell::new(None),plugin_listener:RefCell::new(SendWeak::new()),
            tabs_padding_top:Cell::new(0),tabs_padding_bottom:Cell::new(0),tab_layout:RefCell::new(None),main_rv:RefCell::new(None),work_rv:RefCell::new(None),search_rv:RefCell::new(None),current_rv:RefCell::new(None),
            snapped:Cell::new(0),translation:Cell::new(0),forward_to_recycler:Cell::new(false),tabs_hidden:Cell::new(false),max_translation:Cell::new(0),collapsed:Cell::new(false),rows_collapsed:Cell::new(false),
            floating_rows_height:Cell::new(0),fixed_rows:RefCell::new(empty.clone()),all_rows:RefCell::new(empty)};
        let declaration = CLASS.declare::<HeaderCallbacks>(fields, Self::NAME).with_overlapping_rendering(false)
            .with_interfaces(&crate::views::declared_view::VIEW_INTERFACES, &INTERFACES);
        let original = native_linear_layout_client::LinearLayout::new_subclass(context, attrs, &Self::NAME.to_utf16_vec(), declaration)?;
        let declared = CLASS.borrow(&original)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let this = declared.fields();
        let weak = declared.downgrade()?;
        *this.view.borrow_mut() = Some(weak.clone());
        let rv=native_rect_client::Rect::new()?;rv.set([0,0,i32::MAX,i32::MAX])?;*this.rv_clip.borrow_mut()=Some(Rc::new(rv));
        let header=native_rect_client::Rect::new()?;header.set([0,0,i32::MAX,i32::MAX])?;*this.header_clip.borrow_mut()=Some(Rc::new(header));
        *this.animator.borrow_mut()=Some(native_value_animator_client::ValueAnimator::of_int_pair(0,0)?);
        this.temp_offset.set([0,0]);*this.on_scroll.borrow_mut()=Some(Listener::new(Rc::new(HeaderScroll{header:weak.clone()})));
        let resources=context.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        this.tabs_padding_top.set(resources.dimension(crate::r::DIMEN_ALL_APPS_HEADER_TOP_ADJUSTMENT).map_err(|e|e.into_callback_failure())?);
        this.tabs_padding_bottom.set(resources.dimension(crate::r::DIMEN_ALL_APPS_HEADER_BOTTOM_ADJUSTMENT).map_err(|e|e.into_callback_failure())?);
        Ok(original)
    }
    pub(crate) fn original(&self) -> Result<ViewResult, CallbackFailure> {
        self.original_view_field()?.rooted()
    }
    fn original_view_field(&self)->Result<ViewWeak<Self>,CallbackFailure>{self.view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}

    fn activity(&self)->Result<Rc<Launcher>,CallbackFailure>{let context=self.original()?.view().context()?;crate::views::activity_context::lookup_launcher(Some(&context),&self.activity)}
    fn write_rows(&self,fixed:bool,rows:&Rows){
        let old=if fixed{self.fixed_rows.replace(rows.clone())}else{self.all_rows.replace(rows.clone())};drop(old);
    }
    // Exact current callback/field-read source when available. A caller with
    // no such proof keeps the original independent getter at the same use point.
    fn with_own_view<R>(&self,source:Option<&View>,call:impl FnOnce(&View)->Result<R,CallbackFailure>)->Result<R,CallbackFailure>{
        if let Some(source)=source{call(source)}else{let original=self.original()?;call(original.view())}
    }

    fn finish_inflate(&self,source:&View)->Result<(),CallbackFailure>{
        // LinearLayout's original onFinishInflate is empty. Public getters still
        // return independent results, not an escaping ancestor-cut local loan.
        drop(self.tab_layout.replace(
            source.find_view_by_id(crate::r::ID_TABS as i32)?.map(ViewResult::into_member)));
        let count=source.child_count()?;let mut rows=Vec::new();
        for index in 0..count{let child=source.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(row)=FloatingHeaderRow::from_result(child)?{rows.try_reserve(1).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;rows.push(row);}}
        let rows=Rc::new(rows);self.write_rows(true,&rows);self.write_rows(false,&rows);self.update_floating_rows_height(Some(source))
    }
    pub(super) unsafe fn setup(&self, original: &ViewResult, main: Option<&RecyclerMember>,
        work: Option<&RecyclerMember>, search: Option<&RecyclerMember>, active: i32, tabs_hidden: bool)
        -> Result<(), CallbackFailure> {
        let parent = cast_declared_view::<Self>(original)?.member();
        // Capture the old enhanced-for array once; re-read mAllRows for
        // each setup argument after any previous row callback has returned.
        let rows=self.all_rows.borrow().clone();
        for row in rows.iter(){
            let arguments=self.all_rows.borrow().clone();
            unsafe { row.setup(&parent,&arguments,tabs_hidden) }?;
        }
        drop(rows);
        self.update_expected_height_in_source(Some(original.view()))?;
        self.tabs_hidden.set(tabs_hidden);self.maybe_set_tab_visibility(0)?;
        drop(self.main_rv.replace(main.cloned()));
        drop(self.work_rv.replace(work.cloned()));
        drop(self.search_rv.replace(search.cloned()));
        self.set_active_rv(original.view(), active)?;
        unsafe { self.reset(original.view(), false) }
    }
    pub fn is_set_up(&self)->bool{self.main_rv.borrow().is_some()}
    pub(super) fn set_active_rv(&self, source: &View, kind: i32) -> Result<(), CallbackFailure> {
        let listener=self.on_scroll.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let previous = self.current_rv.borrow().clone();
        if let Some(old) = previous {
            old.with_fields(source, |rv, _| {
                rv.recycler()?.remove_on_scroll_listener(&listener);
                Ok(())
            })?;
        }
        let next=match kind{0=>self.main_rv.borrow().clone(),1=>self.work_rv.borrow().clone(),_=>self.search_rv.borrow().clone()};
        drop(self.current_rv.replace(next));
        let current = self.current_rv.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        current.with_fields(source, |rv, _| rv.recycler()?.add_on_scroll_listener(&listener))?;
        self.maybe_set_tab_visibility(if kind==2{8}else{0})
    }
    fn maybe_set_tab_visibility(&self,visibility:i32)->Result<(),CallbackFailure>{
        self.tab_layout()?.view().set_visibility(if self.tabs_hidden.get() { 8 } else { visibility })
    }
    fn update_floating_rows_height(&self,_source:Option<&View>)->Result<(),CallbackFailure>{
        let rows=self.all_rows.borrow().clone();let mut sum=0i32;
        for row in rows.iter(){sum=sum.wrapping_add(row.expected_height()?);}
        self.floating_rows_height.set(sum);Ok(())
    }
    fn update_expected_height(&self)->Result<(),CallbackFailure>{self.update_expected_height_in_source(None)}
    fn update_expected_height_in_source(&self,source:Option<&View>)->Result<(),CallbackFailure>{self.update_floating_rows_height(source)?;self.max_translation.set(0);if self.rows_collapsed.get(){return Ok(());}
        self.max_translation.set(self.max_translation.get().wrapping_add(self.floating_rows_height.get()));if !self.tabs_hidden.get(){
            let dimension=self.with_own_view(source,|view|view.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.dimension(crate::r::DIMEN_ALL_APPS_TABS_MARGIN_TOP).map_err(|e|e.into_callback_failure()))?;
            self.max_translation.set(self.max_translation.get().wrapping_add(self.tabs_padding_bottom.get().wrapping_add(dimension)));}Ok(())}
    pub fn max_translation(&self)->Result<i32,CallbackFailure>{self.max_translation_with_source(None)}
    pub(crate) fn max_translation_in_source(&self,source:&View)->Result<i32,CallbackFailure>{self.max_translation_with_source(Some(source))}
    fn max_translation_with_source(&self,source:Option<&View>)->Result<i32,CallbackFailure>{let max=self.max_translation.get();if max==0&&(self.tabs_hidden.get()||self.rows_collapsed.get()){
        self.with_own_view(source,|view|view.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.dimension(crate::r::DIMEN_ALL_APPS_SEARCH_BAR_BOTTOM_PADDING).map_err(|e|e.into_callback_failure()))
        }else if max>0&&self.tabs_hidden.get(){Ok(max.wrapping_add(self.with_own_view(source,|view|view.geometry())?[3]))}else{Ok(max)}}
    pub unsafe fn on_height_updated(&self) -> Result<(), CallbackFailure> {
        let previous = self.max_translation.get();
        self.update_expected_height()?;
        if self.max_translation.get() != previous || self.rows_collapsed.get() {
            let parent = self.original()?.view().parent()?;
            if let Some(parent) = parent {
                let view = parent.as_view()?.ok_or_else(|| crate::boundary("FloatingHeader parent is not the original container ViewGroup"))?;
                let container = cast_declared_view::<super::launcher_all_apps_container_view::LauncherAllAppsContainerView>(&view)?;
                unsafe { container.fields().setup_header(container.view()) }?;
            }
        }
        Ok(())
    }
    pub fn apply_vertical_move(&self)->Result<(),CallbackFailure>{self.apply_vertical_move_in_source(None)}
    fn apply_vertical_move_in_source(&self,source:Option<&View>)->Result<(),CallbackFailure>{let uncapped=self.translation.get();self.translation.set(self.translation.get().max(self.max_translation.get().wrapping_neg()));
        // Original short circuit: collapsed rows never read padding here.
        // The RHS translation is read before getPaddingTop(), and mAllRows is
        // captured only after the complete branch condition has returned.
        let out=self.rows_collapsed.get()||{let capped=self.translation.get();
            let padding=self.with_own_view(source,|view|view.geometry())?[3];
            uncapped<capped.wrapping_sub(padding)};
        let rows=self.all_rows.borrow().clone();
        for row in rows.iter(){row.set_vertical_scroll(if out{0}else{uncapped},out)?;}
        drop(rows);
        self.tab_layout()?.view().set_translation_y(self.translation.get() as f32)?;
        // Row callbacks and the tab setter may have changed the padding.
        let padding=self.with_own_view(source,|view|view.geometry())?[3];
        let mut clip_top=padding.wrapping_sub(self.tabs_padding_top.get());if self.tabs_hidden.get(){clip_top=clip_top.wrapping_add(self.tabs_padding_top.get());}
        let rv_clip=self.rv_clip.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        rv_clip.set([0,if self.tabs_hidden.get()||self.rows_collapsed.get(){clip_top}else{0},i32::MAX,i32::MAX])?;
        let header=self.header_clip.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;header.set([0,clip_top,i32::MAX,i32::MAX])?;
        self.with_own_view(source,|view|view.set_clip_bounds(Some(&header)))?;
        for field in [&self.main_rv, &self.work_rv, &self.search_rv] {
            let rv = field.borrow().clone();
            if let Some(rv) = rv {
                rv.rooted()?.view().set_clip_bounds(Some(&rv_clip))?;
            }
        }
        Ok(())
    }
    pub(super) unsafe fn reset(&self, source: &View, animate: bool) -> Result<(), CallbackFailure> {
        let animator = self.animator.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if animator.is_started()?{animator.cancel()?;}
        if animate{
            animator.set_int_values(&[self.translation.get(), 0])?;
            let header = self.original_view_field()?;
            let update = Rc::new(HeaderResetUpdate { header });
            animator.add_update_listener(ValueUpdateListener::local(update))?;
            animator.set_duration(150)?;
            let root = self.original()?;
            let activity = self.activity()?;
            animator.start(root.view().as_reference(), activity.application_context().source_binding())?;
        } else {
            self.translation.set(0);
            self.apply_vertical_move_in_source(Some(source))?;
        }
        self.collapsed.set(false);self.snapped.set(self.max_translation.get().wrapping_neg());
        let current = self.current_rv.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        current.with_fields(source, |base, view| base.scroll_to_top(view.view()))
    }
    pub fn floating_rows_height(&self)->i32{self.floating_rows_height.get()}
    pub fn using_tabs(&self)->bool{!self.tabs_hidden.get()}
    pub fn tabs_additional_padding_bottom(&self)->i32{self.tabs_padding_bottom.get()}
    pub fn snapped_scroll_y(&self)->i32{self.snapped.get()}
    pub(crate) fn clip_top(&self) -> Result<i32, CallbackFailure> {
        let clip = self.header_clip.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(clip.values()?[1])
    }
    pub fn peripheral_protection_height(&self)->Result<i32,CallbackFailure>{
        if self.tabs_hidden.get()||self.rows_collapsed.get()||!self.collapsed.get(){return Ok(0);}
        let bottom=self.tab_layout()?.view().bounds()?[3];let geometry=self.original()?.view().geometry()?;
        Ok(0.max(bottom.wrapping_sub(geometry[3]).wrapping_add(geometry[5]).wrapping_add(self.translation.get())))
    }
    pub fn tab_layout(&self) -> Result<ViewResult, CallbackFailure> {
        let layout = self.tab_layout.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        layout.rooted()
    }
    pub fn find_prediction_row(&self)->Result<Option<ViewMember<crate::appprediction::prediction_row_view::PredictionRowView>>,CallbackFailure>{
        let rows=self.all_rows.borrow().clone();for row in rows.iter(){if let FloatingHeaderRow::Prediction(row)=row{return Ok(Some(row.clone()));}}Ok(None)
    }
    pub(crate) fn fixed_apps_divider(&self) -> Option<ViewMember<crate::appprediction::apps_divider_view::AppsDividerView>> {
        self.fixed_rows.borrow().iter().find_map(|row| match row {
            FloatingHeaderRow::Divider(divider) => Some(divider.clone()),
            _ => None,
        })
    }
    fn listener(&self)->Result<Arc<super::header_plugin_listener::HeaderPluginListener>,CallbackFailure>{
        if let Some(listener)=self.plugin_listener.borrow().upgrade(){return Ok(listener);}
        let original=self.original()?;let listener=super::header_plugin_listener::HeaderPluginListener::new(&original)?;
        *self.plugin_listener.borrow_mut()=Arc::downgrade(&listener);Ok(listener)
    }
    fn attached(&self,view:&View)->Result<(),CallbackFailure>{view.on_attached_to_window_super()?;
        let listener=self.listener()?;crate::uioverrides::plugins::plugin_manager_wrapper::PluginManagerWrapper::get(self.activity()?.application_context())?.add_all_apps_row_listener(listener)
    }
    fn detached(&self,view:&View)->Result<(),CallbackFailure>{view.on_detached_from_window_super()?;
        let listener:Arc<dyn native_systemui_shared::plugins::PluginListener>=self.listener()?;
        crate::uioverrides::plugins::plugin_manager_wrapper::PluginManagerWrapper::get(self.activity()?.application_context())?.remove_listener(&listener)
    }
    fn scrolled(&self,rv:&ViewResult)->Result<(),CallbackFailure>{let current=self.current_rv.borrow().clone();
        if current.as_ref().map_or(true,|current|!current.is_same_object(rv)){return Ok(());}
        let animator=self.animator.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;if animator.is_started()?{animator.cancel()?;}
        let current = all_apps_recycler_view::with_base(rv, |fields| {
            fields.recycler()?.compute_vertical_scroll_offset_in_source(rv.view())
        })?.wrapping_neg();
        let old = self.collapsed.get();
        if self.collapsed.get(){if current<=self.snapped.get(){if current.wrapping_abs()<=self.max_translation.get(){self.snapped.set(current);}}else{self.collapsed.set(false);}self.translation.set(current);}
        else{self.translation.set(current.wrapping_sub(self.snapped.get()).wrapping_sub(self.max_translation.get()));if self.translation.get()>=0{self.translation.set(0);self.snapped.set(current.wrapping_sub(self.max_translation.get()));}
            else if self.translation.get()<=self.max_translation.get().wrapping_neg(){self.collapsed.set(true);self.snapped.set(self.max_translation.get().wrapping_neg());}}
        self.apply_vertical_move()?;
        if old != self.collapsed.get() {
            self.activity()?.apps_view()?.acquire_on_owner()?.fields().invalidate_header()?;
        }
        Ok(())
    }
}
struct HeaderScroll { header: ViewWeak<FloatingHeaderView> }
impl OnScrollListener for HeaderScroll {
    fn on_scrolled(&self, rv: &ViewResult, _dx: i32, _dy: i32) -> Result<(), CallbackFailure> {
        self.header.upgrade(&rv.view().owner())?.fields().scrolled(rv)
    }
}
struct HeaderResetUpdate { header: ViewWeak<FloatingHeaderView> }
impl ValueUpdateAction for HeaderResetUpdate {
    fn update(&self, animator: &ValueAnimator) -> Result<(), CallbackFailure> {
        let value = animator.animated_int_value()?;
        let header = self.header.upgrade_on_owner()?;
        header.fields().translation.set(value);
        header.fields().apply_vertical_move_in_source(Some(header.view()))
    }
}
static INTERFACES: crate::views::declared_view::LauncherViewInterfaces =
    crate::views::declared_view::LauncherViewInterfaces {
        set_insets: Some(|result, insets| {
            let declared = CLASS.borrow(result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            unsafe { declared.fields().set_insets(declared.view(), insets) }
        }),
        ..crate::views::declared_view::LauncherViewInterfaces::INHERITED
    };

struct HeaderCallbacks;

impl ViewOverrides<FloatingHeaderView> for HeaderCallbacks {
    const CALLBACKS: ViewCallbacks<FloatingHeaderView> = ViewCallbacks {
        on_finish_inflate: Some(|entry| entry.fields().finish_inflate(entry.view())),
        on_attached_to_window: Some(|entry| entry.fields().attached(entry.view())),
        on_detached_from_window: Some(|entry| entry.fields().detached(entry.view())),
        ..ViewCallbacks::INHERITED
    };
}
