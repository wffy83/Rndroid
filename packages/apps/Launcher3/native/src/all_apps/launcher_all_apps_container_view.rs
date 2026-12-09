// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherAllAppsContainerView/ActivityAllAppsContainerView allocation.
//! RelativeLayout, AndroidX RecyclerView and the APP's adapters keep their
//! original owners; this object holds only their actual Android fields.
use super::{adapter_holder::{AdapterHolder,MAIN,WORK,SEARCH},
    alphabetical_apps_list::{AlphabeticalAppsList,WorkItems}, all_apps_store::{AllAppsStore,OnUpdateListener},
    all_apps_recycler_view::{self, RecyclerFields, SearchRecyclerView}, floating_header_view::FloatingHeaderView,
    search::{apps_search_container_layout::AppsSearchContainerLayout,default_search_adapter_provider::DefaultSearchAdapterProvider},
    search_transition_controller::SearchTransitionController,work_profile_manager::WorkProfileManager};
use crate::{launcher::Launcher,views::{declared_view::DeclaredClass,declared_view::cast_declared_view,
    recycler_view_fast_scroller::RecyclerViewFastScroller,spring_relative_layout::SpringRelativeLayout,scrim_view::ScrimView}};
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewCallbacks, ViewClass, ViewOverrides};
use native_view_client::object_abi::WindowInsetsValue;
use native_view_client::{ConstructorContext, OwnedView, View, ViewMember, ViewResult, ViewWeak};
use native_system_resources_client::XmlParserSdkView;
use native_androidx_recyclerview::scroll_listener::{Listener,OnScrollListener};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak},sync::Arc};
pub struct LauncherAllAppsContainerView {
    activity:Weak<Launcher>,view:RefCell<Option<ViewWeak<Self>>>,
    spring:RefCell<Option<Rc<SpringRelativeLayout>>>,store:RefCell<Option<Rc<AllAppsStore>>>,
    holders:[RefCell<Option<Rc<AdapterHolder>>>; 3],work:RefCell<Option<Rc<WorkProfileManager>>>,
    provider:RefCell<Option<Rc<DefaultSearchAdapterProvider>>>,transition:RefCell<Option<Rc<SearchTransitionController>>>,
    header: RefCell<Option<ViewMember<FloatingHeaderView>>>,
    bottom_sheet_background: RefCell<Option<ViewMember>>,
    bottom_sheet_handle: RefCell<Option<ViewMember>>,
    search_results: RefCell<Option<ViewMember<SearchRecyclerView>>>,
    fast_scroller: RefCell<Option<ViewMember<RecyclerViewFastScroller>>>,
    search_container: RefCell<Option<ViewMember>>,
    search_manager: RefCell<Option<ViewMember<AppsSearchContainerLayout>>>,
    scrim:RefCell<Option<ViewMember<ScrimView>>>,scroll_listener:RefCell<Option<Rc<Listener>>>,
    header_paint:RefCell<Option<native_graphics_paint_client::Paint>>,nav_paint:RefCell<Option<native_graphics_paint_client::Paint>>,
    insets:RefCell<Option<native_rect_client::Rect>>,path:RefCell<Option<native_graphics_path_sdk::Path>>,tmp_rect:Cell<[f32;4]>,
    scrim_color:Cell<u32>,header_threshold:Cell<f32>,header_protection_color:Cell<u32>,
    header_color:Cell<u32>,tabs_alpha:Cell<i32>,bottom_alpha:Cell<f32>,background_color:Cell<u32>,
    corner_radii:RefCell<Option<[f32;8]>>,using_tabs:Cell<bool>,has_work:Cell<bool>,searching:Cell<bool>,
    nav_height:Cell<i32>,force_bottom_visible:Cell<bool>,rebind_after_search:Cell<bool>,
    // Launcher owns this controller and the controller holds this container; back edge weak.
    transition_controller:RefCell<Option<std::rc::Weak<super::all_apps_transition_controller::AllAppsTransitionController>>>,
    personal_user:Cell<i32>,
}
pub(crate) static CLASS: ViewClass<LauncherAllAppsContainerView> = ViewClass::new();

impl DeclaredClass for LauncherAllAppsContainerView {
    const NAME:&'static str="com.android.launcher3.allapps.LauncherAllAppsContainerView";    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}

// Clone the actual field under its short read. View admission and callbacks
// happen after the storage loan and hold the same selected object through return.
fn required_member<T>(field: &RefCell<Option<ViewMember<T>>>) -> Result<ViewMember<T>, CallbackFailure> {
    let member = field.borrow().clone();
    member.ok_or_else(native_throwable_sdk::null_pointer_failure)
}

fn root_field<T>(field: &RefCell<Option<ViewMember<T>>>) -> Result<ViewResult, CallbackFailure> {
    required_member(field)?.rooted()
}

fn with_field<T, R>(field: &RefCell<Option<ViewMember<T>>>,
    body: impl FnOnce(&ViewResult) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
    body(&root_field(field)?)
}

fn own_field<T>(field: &RefCell<Option<ViewMember<T>>>, source: &View)
    -> Result<OwnedView<T>, CallbackFailure> {
    required_member(field)?.acquire(&source.owner())
}

fn find_declared<T: DeclaredClass>(source: &View, id: u32)
    -> Result<Option<ViewMember<T>>, CallbackFailure> {
    source.find_view_by_id(id as i32)?.as_ref()
        .map(|result| Ok(cast_declared_view::<T>(result)?.member()))
        .transpose()
}

impl LauncherAllAppsContainerView {
    const NAME_UTF16: [u16; Self::NAME.len()] =
        native_activity_client::image::ascii_class(Self::NAME);

    unsafe fn set_insets(&self,view:&View,insets:[i32;4])->Result<(),CallbackFailure>{unsafe { self.set_container_insets(view,insets) }}

    pub unsafe fn construct(context:&ConstructorContext,attrs:Option<&XmlParserSdkView>,style:i32,
        activity:Weak<Launcher>)->Result<ViewResult,CallbackFailure>{
        let fields=Self{activity,view:RefCell::new(None),spring:RefCell::new(None),store:RefCell::new(None),
            holders:std::array::from_fn(|_| RefCell::new(None)),work:RefCell::new(None),provider:RefCell::new(None),transition:RefCell::new(None),
            header: RefCell::new(None), bottom_sheet_background: RefCell::new(None),
            bottom_sheet_handle: RefCell::new(None), search_results: RefCell::new(None),
            fast_scroller: RefCell::new(None), search_container: RefCell::new(None),
            search_manager: RefCell::new(None), scrim: RefCell::new(None),
            scroll_listener:RefCell::new(None),header_paint:RefCell::new(None),nav_paint:RefCell::new(None),
            insets:RefCell::new(None),path:RefCell::new(None),tmp_rect:Cell::new([0.0;4]),scrim_color:Cell::new(0),header_threshold:Cell::new(0.0),
            header_protection_color:Cell::new(0),header_color:Cell::new(0),tabs_alpha:Cell::new(0),bottom_alpha:Cell::new(1.0),background_color:Cell::new(0),
            corner_radii:RefCell::new(None),using_tabs:Cell::new(false),has_work:Cell::new(false),searching:Cell::new(false),nav_height:Cell::new(0),
            force_bottom_visible:Cell::new(false),rebind_after_search:Cell::new(false),transition_controller:RefCell::new(None),
            personal_user:Cell::new(0)};
        let declaration = CLASS.declare::<AllAppsCallbacks>(fields, Self::NAME)
            .with_interfaces(&crate::views::declared_view::VIEW_INTERFACES, &INTERFACES);
        let original = native_relative_layout_client::RelativeLayout::new_subclass(context, attrs, style, &Self::NAME_UTF16, declaration)?;
        let original = CLASS.own(original)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let this = original.fields();
        let weak = original.downgrade()?;
        let view_binding = weak.erase();
        *this.view.borrow_mut()=Some(weak.clone());
        *this.spring.borrow_mut()=Some(Rc::new(SpringRelativeLayout::new(context, attrs, view_binding.clone())?));
        // Original ActivityAllAppsContainerView instance initializers, after
        // the complete SpringRelativeLayout superclass and before ctor body.
        this.personal_user.set(native_process_priority_client::my_user_handle());
        *this.header_paint.borrow_mut()=Some(native_graphics_paint_client::Paint::new(1)?);
        *this.insets.borrow_mut()=Some(native_rect_client::Rect::new()?);
        let store=AllAppsStore::new()?;
        *this.store.borrow_mut()=Some(store);
        *this.scroll_listener.borrow_mut()=Some(Listener::new(Rc::new(ContainerScroll{view:weak.clone()})));
        *this.path.borrow_mut()=Some(native_graphics_path_sdk::Path::new()?);
        this.tmp_rect.set([0.0;4]);
        let launcher=crate::views::activity_context::lookup_launcher(Some(context),&this.activity)?;
        // The actual constructor Context owns the Activity at this use.
        // Persistent reverse references do not re-publish the enclosing UI.
        this.scrim_color.set(crate::util::themes::attr_color(context,crate::r::ATTR_ALLAPPSSCRIMCOLOR)?);
        let resources=original.view().resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        this.header_threshold.set(resources.dimension(crate::r::DIMEN_DYNAMIC_GRID_CELL_BORDER_SPACING).map_err(|error|error.into_callback_failure())? as f32);
        this.header_protection_color.set(crate::util::themes::attr_color(context,crate::r::ATTR_ALLAPPSHEADERPROTECTIONCOLOR)?);
        let users=launcher.base.user_manager()?;
        let stats=launcher.stats_log_manager()?;
        *this.work.borrow_mut()=Some(WorkProfileManager::new(users,weak.clone(),stats,this.personal_user.get()));
        let mut nav=native_graphics_paint_client::Paint::new(0)?;
        nav.set_color(crate::util::themes::nav_bar_scrim_color(&launcher)?);*this.nav_paint.borrow_mut()=Some(nav);
        let listener:Rc<dyn OnUpdateListener>=Rc::new(StoreListener{view:weak.clone()});
        this.with_apps_store(|store|store.add_update_listener(Some(listener)))?;
        let focus = Rc::new(ContainerFocus { view: weak.clone() });
        let focus_listener = native_view_client::FocusListener::new(focus, Some(&view_binding));
        original.view().set_focus_listener(Some(&focus_listener))?;
        unsafe { this.init_content(original.result()) }?;
        *this.transition.borrow_mut() = Some(Rc::new(SearchTransitionController::new(weak)));
        Ok(original.into_result())
    }
    fn original_view_field(&self)->Result<ViewWeak<Self>,CallbackFailure>{self.view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    pub fn original(&self) -> Result<ViewResult, CallbackFailure> {
        self.original_view_field()?.rooted()
    }
    fn original_in_source(&self,source:&View)->Result<ViewResult,CallbackFailure>{
        self.original_view_field()?.result_in_source(source)
    }
    pub fn activity(&self)->Result<Rc<Launcher>,CallbackFailure>{let original=self.original()?;self.activity_in_source(original.view())}
    pub(crate) fn activity_in_source(&self,source:&View)->Result<Rc<Launcher>,CallbackFailure>{
        crate::views::activity_context::lookup_launcher(Some(&source.context()?),&self.activity)
    }
    /// The same Store data can escape as an ordinary MAIN Rc. It does not
    /// implicitly keep the enclosing UI; actual callbacks accept their UI.
    pub fn apps_store(&self)->Result<Rc<AllAppsStore>,CallbackFailure>{
        self.store.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original direct read of final mAllAppsStore. Its declaring container's
    /// actual Full/functional field source continuously retains this same field
    /// and its owned data. UI used by the enclosing operation stays held by
    /// the supplied actual receiver, not a second Store/source protocol.
    fn with_apps_store<R>(&self,
        call:impl FnOnce(&Rc<AllAppsStore>)->Result<R,CallbackFailure>)->Result<R,CallbackFailure>{
        let store=self.store.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        call(&store)
    }
    pub fn work_manager(&self)->Result<Rc<WorkProfileManager>,CallbackFailure>{self.work.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    pub fn spring(&self)->Result<Rc<SpringRelativeLayout>,CallbackFailure>{self.spring.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}

    pub(crate) fn header(&self, source: &View) -> Result<OwnedView<FloatingHeaderView>, CallbackFailure> {
        own_field(&self.header, source)
    }

    pub(super) fn bind_fast_scrollbar_in_source(&self, rv: &ViewResult, recycler: &RecyclerFields)
        -> Result<(), CallbackFailure> {
        let bar = own_field(&self.fast_scroller, rv.view())?;
        recycler.bind_fast_scrollbar(&bar, rv)
    }

    fn search_manager(&self, source: &View)
        -> Result<OwnedView<AppsSearchContainerLayout>, CallbackFailure> {
        own_field(&self.search_manager, source)
    }

    pub fn main_adapter_provider(&self)->Result<Rc<DefaultSearchAdapterProvider>,CallbackFailure>{self.provider.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn holder(&self, kind: i32) -> Result<Rc<AdapterHolder>, CallbackFailure> {
        self.holders[kind as usize].borrow().clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn set_holder(&self, kind: i32, value: Rc<AdapterHolder>) {
        let retired = self.holders[kind as usize].replace(Some(value));
        drop(retired);
    }
    pub(crate) fn layout_inflater(&self)->Result<native_layout_inflater_client::LayoutInflater,CallbackFailure>{
        let original=self.original()?;self.layout_inflater_in_source(original.view())
    }
    fn layout_inflater_in_source(&self,source:&View)->Result<native_layout_inflater_client::LayoutInflater,CallbackFailure>{
        native_layout_inflater_client::LayoutInflater::from_context(&source.context()?)
    }
    unsafe fn init_content(&self,original:&ViewResult)->Result<(),CallbackFailure>{
        let activity=self.activity_in_source(original.view())?;
        let provider=DefaultSearchAdapterProvider::new(&activity);
        *self.provider.borrow_mut()=Some(provider.clone());
        self.with_apps_store(|store|{
        for kind in [MAIN,WORK,SEARCH]{
            let work:Option<Rc<dyn WorkItems>>=if kind==WORK{Some(self.work_manager()?)}else{None};
            let apps=AlphabeticalAppsList::new(&activity,
                if kind==SEARCH{None}else{Some(store)},work)?;
            let holder=AdapterHolder::new(kind,apps,original,&activity,provider.clone())?;
            self.set_holder(kind, holder);
        }Ok(())})?;
        let source = original.view();
        let inflater = self.layout_inflater_in_source(source)?;
        inflater.inflate_with_attach(crate::r::LAYOUT_ALL_APPS_CONTENT, Some(source), true)?;
        drop(self.header.replace(find_declared(source, crate::r::ID_ALL_APPS_HEADER)?));
        drop(self.bottom_sheet_background.replace(
            source.find_view_by_id(crate::r::ID_BOTTOM_SHEET_BACKGROUND as i32)?.map(ViewResult::into_member)));
        drop(self.bottom_sheet_handle.replace(
            source.find_view_by_id(crate::r::ID_BOTTOM_SHEET_HANDLE_AREA as i32)?.map(ViewResult::into_member)));
        drop(self.search_results.replace(find_declared(source, crate::r::ID_SEARCH_RESULTS_LIST_VIEW)?));
        drop(self.fast_scroller.replace(find_declared(source, crate::r::ID_FAST_SCROLLER)?));
        let popup = source.find_view_by_id(crate::r::ID_FAST_SCROLLER_POPUP as i32)?;
        {
            let scroller = own_field(&self.fast_scroller, source)?;
            unsafe { scroller.fields().set_popup_view(popup.as_ref(), scroller.view()) }?;
        }
        let search = inflater.inflate_with_attach(
            crate::r::LAYOUT_SEARCH_CONTAINER_ALL_APPS, Some(source), false)?;
        drop(self.search_container.replace(Some(search.member().clone())));
        source.add_view_default(Some(search.view()))?;
        // mSearchUiManager is assigned after mSearchContainer's addView.
        let manager = cast_declared_view::<AppsSearchContainerLayout>(&search)?.member();
        drop(self.search_manager.replace(Some(manager)));
        Ok(())
    }
    unsafe fn finish_inflate(&self,source:&View)->Result<(),CallbackFailure>{
        // Holder setup registers callbacks/objects: retain the independent RV
        // result at that acceptance point, not a parent-source local View.
        unsafe { self.holder(SEARCH)?.setup(&root_field(&self.search_results)?,Some(Rc::new(|_|Ok(false))),self,source) }?;
        unsafe { self.rebind_adapters(true,source) }?;
        let context=source.context()?;let corner=crate::util::themes::dialog_corner_radius(&context)?;
        *self.corner_radii.borrow_mut()=Some([corner,corner,corner,corner,0.0,0.0,0.0,0.0]);
        self.background_color.set(crate::util::themes::attr_color(&context,crate::r::ATTR_MATERIALCOLORSURFACEDIM)?);
        self.update_background_visibility_in_source(&self.activity_in_source(source)?.as_ref().device_profile()?)?;
        // initializeSearch publishes this original member into Search's Fields;
        // keep its existing independent result through that original store.
        let original=self.original_in_source(source)?;
        let manager = self.search_manager(source)?;
        manager.fields().initialize_search(&original, manager.view())
    }
    pub fn active_recycler_view(&self)->Result<ViewResult,CallbackFailure>{
        if self.searching.get(){return root_field(&self.search_results);}
        if self.using_tabs.get(){return Err(crate::boundary("positive work-tab active-page selection not selected at cold initial layout"));}
        self.holder(MAIN)?.recycler_view()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn should_container_scroll(&self, source: &View,
        event: native_motion_event_client::BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        let launcher = self.activity_in_source(source)?;
        let layer = launcher.drag_layer()?.rooted()?;
        let origin = layer.view().bounds_on_screen()?;
        let x = origin[0] as f32 + event.x(0)?;
        let y = origin[1] as f32 + event.y(0)?;
        let over = |view: &View| -> Result<bool, CallbackFailure> {
            let bounds = view.bounds_on_screen()?;
            Ok(x >= bounds[0] as f32 && x < bounds[2] as f32
                && y >= bounds[1] as f32 && y < bounds[3] as f32)
        };
        for field in [&self.search_container, &self.bottom_sheet_handle] {
            let member = field.borrow().clone();
            if let Some(member) = member {
                if over(member.rooted()?.view())? {
                    return Ok(true);
                }
            }
        }
        let recycler = if self.searching.get() || self.using_tabs.get() {
            Some(self.active_recycler_view()?)
        } else {
            self.holder(MAIN)?.recycler_view()?
        };
        let Some(recycler) = recycler else { return Ok(true); };
        let scrollbar = all_apps_recycler_view::with_base(&recycler, |view| Ok(view.scrollbar()))?;
        if let Some(scrollbar) = scrollbar {
            let scrollbar = scrollbar.acquire(&source.owner())?;
            if scrollbar.fields().thumb_offset_y() >= 0 && over(scrollbar.view())? {
                return Ok(false);
            }
        }
        let panel = root_field(&self.bottom_sheet_background)?;
        let visible = if panel.view().visibility()? == 0 { panel.view() } else { source };
        if !over(visible)? {
            return Ok(true);
        }
        Ok(recycler.view().compute_vertical_scroll_offset()? == 0)
    }
    pub fn is_search_supported(&self)->bool{true}
    pub fn is_searching(&self)->bool{self.searching.get()}
    fn is_search_bar_on_bottom(&self, source: &View) -> Result<bool, CallbackFailure> {
        let activity = self.activity_in_source(source)?;
        if !crate::config::feature_flags::FeatureFlags::enable_floating_search_bar(activity.application_context())? {
            return Ok(false);
        }
        with_field(&self.search_container, |view| {
            let params = view.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            Ok(native_relative_layout_client::RelativeLayout::get_rule(&params, 12)? == -1)
        })
    }
    fn check_container_type(found:Option<&native_view_client::ScopedViewResult<'_>>)->Result<(),CallbackFailure>{
        let Some(found)=found else{return Ok(());};
        if found.is_view_group(){return Ok(());}
        // The Java getter's ViewGroup checkcast accepts null and uses the
        // actual View class, including builtin classes without an APP facet.
        let actual=found.class_name();
        let suffix=" cannot be cast to android.view.ViewGroup";
        let capacity=actual.len().checked_add(suffix.len()).ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
        let mut message=Vec::new();message.try_reserve_exact(capacity).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        message.extend_from_slice(actual);message.extend(suffix.encode_utf16());
        Err(native_throwable_sdk::class_cast_message(Some(&message)))
    }
    fn apps_recycler_view_container(&self,source:&View)->Result<Option<ViewResult>,CallbackFailure>{
        if self.using_tabs.get(){return Err(crate::boundary("positive AllAppsPagedView container not selected by actual work matcher"));}
        // findViewById remains a genuine independent API result.
        let found=source.find_view_by_id(crate::r::ID_APPS_LIST_VIEW as i32)?;
        Self::check_container_type(found.as_ref())?;Ok(found)
    }
    fn with_apps_recycler_view_container<R>(&self,source:&View,
        call:impl FnOnce(Option<&native_view_client::ScopedViewResult<'_>>)->Result<R,CallbackFailure>)->Result<R,CallbackFailure>{
        if self.using_tabs.get(){return Err(crate::boundary("positive AllAppsPagedView container not selected by actual work matcher"));}
        source.with_found_view_by_id(crate::r::ID_APPS_LIST_VIEW as i32, |found| {
            Self::check_container_type(found)?;
            call(found)
        })
    }
    unsafe fn update_search_results_visibility(&self,source:&View)->Result<(),CallbackFailure>{
        // Original isSearching() chooses one branch before the first setter.
        let searching=self.searching.get();
        with_field(&self.search_results, |view| view.view().set_visibility(if searching { 0 } else { 8 }))?;
        self.with_apps_recycler_view_container(source, |found| {
            found.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .view().set_visibility(if searching { 8 } else { 0 })
        })?;
        with_field(&self.header, |view| view.view().set_visibility(if searching { 8 } else { 0 }))?;
        // Each subsequent Java mHeader field expression is a fresh read.
        if self.header(source)?.fields().is_set_up() {
            let header = self.header(source)?;
            header.fields().set_active_rv(header.view(), if self.searching.get() { SEARCH } else { MAIN })?;
        }
        Ok(())
    }
    unsafe fn rebind_adapters(&self,force:bool,source:&View)->Result<(),CallbackFailure>{
        let transition=self.transition.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;if transition.is_running(){
            self.rebind_after_search.set(true);return Ok(());}
        unsafe { self.update_search_results_visibility(source) }?;
        let show_tabs=self.has_work.get();if show_tabs==self.using_tabs.get()&&!force{return Ok(());}
        if !crate::config::feature_flags::FeatureFlags::enable_search_result_background_drawables(self.activity_in_source(source)?.application_context())?{
            let decoration=self.main_adapter_provider()?.decorator();
            {
                let search = own_field(&self.search_results, source)?;
                let recycler = search.fields().base.recycler()?;
                unsafe { recycler.remove_item_decoration_in_source(&decoration, search.view()) }?;
            }
            {
                let search = own_field(&self.search_results, source)?;
                let recycler = search.fields().base.recycler()?;
                unsafe { recycler.add_item_decoration_in_source(&decoration, search.view()) }?;
            }
        }
        unsafe { self.replace_apps_rv_container(show_tabs,source) }?;self.using_tabs.set(show_tabs);
        unsafe { self.with_apps_store(|store|{
        for kind in [MAIN,WORK,SEARCH]{self.holder(kind)?.with_recycler_view(|rv|store.unregister_icon_container(rv))?;}
        if self.using_tabs.get(){return Err(crate::boundary("actual managed work apps select the unpaired tabs setup"));}
        let main=source.find_view_by_id(crate::r::ID_APPS_LIST_VIEW as i32)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.holder(MAIN)?.setup(&main,None,self,source)?;self.holder(WORK)?.clear_recycler();
        self.setup_header(source)?;
        if self.is_search_bar_on_bottom(source)?{with_field(&self.fast_scroller,|bar|{
            let params=bar.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            native_relative_layout_client::RelativeLayout::add_rule(&params,2,crate::r::ID_SEARCH_CONTAINER_ALL_APPS as i32)?;
            native_relative_layout_client::RelativeLayout::remove_rule(&params,12)?;
            let mut margins=params.margins()?;margins[3]=self.dimension(crate::r::DIMEN_FASTSCROLL_BOTTOM_MARGIN_FLOATING_SEARCH,source)?;params.set_margin_fields(margins)})?;}
        for kind in [MAIN,WORK,SEARCH]{self.holder(kind)?.with_recycler_view(|rv|store.register_icon_container(rv))?;}Ok(())}) }
    }
    unsafe fn replace_apps_rv_container(&self,tabs:bool,source:&View)->Result<(),CallbackFailure>{
        for kind in [MAIN, WORK] {
            let holder = self.holder(kind)?;
            if !holder.has_recycler_view() { continue; }
            holder.with_recycler_fields(source, |current| {
                let (base, rv) = current.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                base.recycler()?.set_layout_manager_in_source(None, rv.view())
            })?;
            holder.with_recycler_fields(source, |current| {
                let (base, rv) = current.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                base.recycler()?.set_adapter_in_source(None, rv.view())
            })?;
        }
        let old=self.apps_recycler_view_container(source)?;
        let index=match &old{Some(old)=>source.index_of_child(old.view())?,None=>-1};
        source.remove_view(old.as_ref().map(|old|old.view()))?;
        let resource=if tabs{crate::r::LAYOUT_ALL_APPS_TABS}else{crate::r::LAYOUT_ALL_APPS_RV_LAYOUT};
        let next=self.layout_inflater_in_source(source)?.inflate_with_attach(resource,Some(source),false)?;
        source.add_view_at(Some(next.view()),index)?;
        if tabs{return Err(crate::boundary("actual work profiles require original AllAppsPagedView setup"));}
        self.work_manager()?.detach_work_mode_switch()?;
        self.remove_custom_rules(next.view(),source)?;
        with_field(&self.search_results,|search|self.remove_custom_rules(search.view(),source))?;
        if self.is_search_bar_on_bottom(source)?{
            self.align_parent_top(next.view(),tabs,source)?;
            with_field(&self.search_results,|search|self.align_parent_top(search.view(),false,source))?;
            self.layout_above_search(next.view(),source)?;
            with_field(&self.search_results,|search|self.layout_above_search(search.view(),source))?;
        }else{self.layout_below_search(next.view(),tabs,source)?;
            with_field(&self.search_results,|search|self.layout_below_search(search.view(),false,source))?;}
        unsafe { self.update_search_results_visibility(source) }
    }
    fn relative_params(&self, view: &View, source: &View)
        -> Result<Option<native_view_client::LayoutParams>, CallbackFailure> {
        let params = view.layout_params()?;
        if native_relative_layout_client::RelativeLayout::check_layout_params(source, params.as_ref())? {
            Ok(params)
        } else {
            Ok(None)
        }
    }
    fn remove_custom_rules(&self, view: &View, source: &View) -> Result<(), CallbackFailure> {
        if let Some(params) = self.relative_params(view, source)? {
            for rule in [2, 6, 10] {
                native_relative_layout_client::RelativeLayout::remove_rule(&params, rule)?;
            }
        }
        Ok(())
    }
    fn align_parent_top(&self, view: &View, tabs: bool, source: &View) -> Result<(), CallbackFailure> {
        if let Some(params) = self.relative_params(view, source)? {
            native_relative_layout_client::RelativeLayout::add_boolean_rule(&params, 10)?;
            let mut margins = params.margins()?;
            margins[1] = if tabs {
                self.dimension(crate::r::DIMEN_ALL_APPS_HEADER_PILL_HEIGHT, source)?
            } else {
                0
            };
            params.set_margin_fields(margins)?;
        }
        Ok(())
    }
    fn layout_above_search(&self, view: &View, source: &View) -> Result<(), CallbackFailure> {
        if let Some(params) = self.relative_params(view, source)? {
            native_relative_layout_client::RelativeLayout::add_rule(
                &params, 2, crate::r::ID_SEARCH_CONTAINER_ALL_APPS as i32)?;
        }
        Ok(())
    }
    fn layout_below_search(&self, view: &View, tabs: bool, source: &View) -> Result<(), CallbackFailure> {
        if let Some(params) = self.relative_params(view, source)? {
            native_relative_layout_client::RelativeLayout::add_rule(
                &params, 6, crate::r::ID_SEARCH_CONTAINER_ALL_APPS as i32)?;
            let mut margin = self.dimension(crate::r::DIMEN_ALL_APPS_HEADER_TOP_MARGIN, source)?;
            if tabs {
                margin = margin.wrapping_add(self.dimension(crate::r::DIMEN_ALL_APPS_HEADER_PILL_HEIGHT, source)?);
            }
            let mut margins = params.margins()?;
            margins[1] = margin;
            params.set_margin_fields(margins)?;
        }
        Ok(())
    }
    fn dimension(&self,id:u32,source:&View)->Result<i32,CallbackFailure>{source.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .dimension(id).map_err(|error|error.into_callback_failure())}
    pub(crate) unsafe fn setup_header(&self,source:&View)->Result<(),CallbackFailure>{
        with_field(&self.header, |view| view.view().set_visibility(0))?;
        let tabs_hidden=!self.using_tabs.get();
        {
            // Capture receiver first; original setup arguments are evaluated next.
            let header = self.header(source)?;
            let main = self.holder(MAIN)?.capture_recycler()?;
            let work = self.holder(WORK)?.capture_recycler()?;
            let search = self.holder(SEARCH)?.capture_recycler()?;
            unsafe { header.fields().setup(
                header.result(),
                main.as_ref().map(|(member, _)| member),
                work.as_ref().map(|(member, _)| member),
                search.as_ref().map(|(member, _)| member),
                if self.searching.get() { SEARCH } else { MAIN },
                tabs_hidden,
            ) }?;
        }
        let padding = {
            let header = self.header(source)?;
            header.fields().max_translation_in_source(header.view())?
        };
        for kind in [MAIN,WORK,SEARCH]{let holder=self.holder(kind)?;let mut rect=holder.padding.values()?;rect[1]=padding;holder.padding.set(rect)?;
            holder.apply_padding(self)?;
            holder.with_recycler_fields(source, |rv| {
                if let Some((base, rv)) = rv { base.scroll_to_top(rv.view())?; }
                Ok(())
            })?;
        }
        with_field(&self.header, |header| self.remove_custom_rules(header.view(), source))?;
        if self.is_search_bar_on_bottom(source)? {
            with_field(&self.header, |header| self.align_parent_top(header.view(), false, source))
        } else {
            with_field(&self.header, |header| self.layout_below_search(header.view(), false, source))
        }
    }
    pub(super) fn on_initialize_recycler_view(&self, recycler: &RecyclerFields) -> Result<(), CallbackFailure> {
        let listener = self.scroll_listener.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        recycler.recycler()?.add_on_scroll_listener(&listener)
    }
    fn attached(&self,view:&View)->Result<(),CallbackFailure>{
        view.on_attached_to_window_super()?;
        let original=self.original_in_source(view)?;let listener=crate::views::activity_context::DeviceProfileListener::for_view(&original)?;
        self.activity_in_source(view)?.add_on_device_profile_change_listener(&listener)
    }
    fn detached(&self,view:&View)->Result<(),CallbackFailure>{
        view.on_detached_from_window_super()?;
        let original=self.original_in_source(view)?;let listener=crate::views::activity_context::DeviceProfileListener::for_view(&original)?;
        self.activity_in_source(view)?.remove_on_device_profile_change_listener(&listener)
    }
    pub fn set_scrim_view(&self,value:Option<&ViewMember<ScrimView>>)->Result<(),CallbackFailure>{
        let retired = self.scrim.replace(value.cloned());
        drop(retired);
        Ok(())
    }
    pub(crate) fn invalidate_header(&self)->Result<(),CallbackFailure>{
        let scrim=self.scrim.borrow().clone();
        if let Some(scrim)=scrim{scrim.rooted()?.view().invalidate()?;}
        Ok(())
    }
    pub fn set_bottom_sheet_alpha(&self,alpha:f32)->Result<(),CallbackFailure>{self.bottom_alpha.set(if self.activity()?.device_profile()?.is_tablet{1.0}else{alpha});Ok(())}
    pub(super) fn bottom_sheet_alpha(&self) -> f32 { self.bottom_alpha.get() }
    pub fn nav_bar_scrim_height(&self)->i32{self.nav_height.get()}
    pub fn hide_search_keyboard(&self, source: &View) -> Result<(), CallbackFailure> {
        let manager = self.search_manager(source)?;
        manager.fields().extended()?.hide_keyboard(manager.view())
    }
    pub(crate) unsafe fn reset_for_home(&self, source: &View, animate: bool) -> Result<(), CallbackFailure> {
        for kind in [MAIN, WORK, SEARCH] {
            self.holder(kind)?.with_recycler_fields(source, |rv| {
                if let Some((base, rv)) = rv { base.scroll_to_top(rv.view())?; }
                Ok(())
            })?;
        }
        let scroller = self.fast_scroller.borrow().clone();
        if let Some(scroller) = scroller {
            scroller.acquire(&source.owner())?.fields().end_fast_scrolling()?;
        }
        {
            let header = self.header(source)?;
            if header.view().visibility()? == 0 {
                unsafe { header.fields().reset(header.view(), animate) }?;
            }
        }
        self.force_bottom_visible.set(false);
        self.update_background_visibility_in_source(&self.activity_in_source(source)?.device_profile()?)?;
        self.update_header_scroll(0, source)?;
        self.search_manager(source)?.fields().reset_search()?;
        self.animate_to_search_state(false)?;
        if self.searching.get() { self.work_manager()?.reset()?; }
        Ok(())
    }
    pub fn prediction_row(&self, source: &View)
        -> Result<Option<ViewMember<crate::appprediction::prediction_row_view::PredictionRowView>>, CallbackFailure> {
        self.header(source)?.fields().find_prediction_row()
    }
    pub fn set_all_apps_transition_controller(&self,value:&Rc<super::all_apps_transition_controller::AllAppsTransitionController>)->Result<(),CallbackFailure>{
        // setupViews supplies this same Launcher's controller, which Launcher
        // owns; this View field is its weak back edge. Independent registrations
        // keep their own existing sources and are not merged with this field.
        let old=self.transition_controller.replace(Some(Rc::downgrade(value)));
        drop(old);
        Ok(())
    }
    pub fn update_background_visibility(&self,profile:&Arc<crate::device_profile::DeviceProfile>)->Result<(),CallbackFailure>{
        let _original=self.original()?;self.update_background_visibility_in_source(profile)
    }
    fn update_background_visibility_in_source(&self,profile:&Arc<crate::device_profile::DeviceProfile>)->Result<(),CallbackFailure>{
        with_field(&self.bottom_sheet_background, |view| view.view().set_visibility(
            if profile.is_tablet || self.force_bottom_visible.get() { 0 } else { 8 }))
    }
    pub unsafe fn on_device_profile_changed(&self,profile:&Arc<crate::device_profile::DeviceProfile>,source:&View)->Result<(),CallbackFailure>{
        for kind in [MAIN,WORK,SEARCH]{let holder=self.holder(kind)?;holder.adapter.set_apps_per_row(profile.num_shown_all_apps_columns)?;
            holder.with_recycler_fields(source, |rv| {
                if let Some((base, rv)) = rv {
                    let recycler = base.recycler()?;
                    recycler.swap_adapter_in_source(recycler.adapter(), true, rv.view())?;
                    recycler.recycled_view_pool_in_source(rv.view())?.clear()?;
                }
                Ok(())
            })?;
        }
        self.update_background_visibility_in_source(profile)?;
        let color=crate::util::themes::nav_bar_scrim_color(self.activity_in_source(source)?.as_ref())?;
        let changed={let mut paint=self.nav_paint.borrow_mut();let paint=paint.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if paint.color()!=color{paint.set_color(color);true}else{false}};
        if changed{source.invalidate()?;}Ok(())
    }
    unsafe fn set_container_insets(&self,view:&View,insets:[i32;4])->Result<(),CallbackFailure>{
        self.insets.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set(insets)?;
        let profile=self.activity_in_source(view)?.device_profile()?;self.apply_adapter_paddings(&profile)?;
        let params=view.layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;let mut margins=params.margins()?;
        margins[0]=insets[0];margins[2]=insets[2];params.set_margin_fields(margins)?;view.set_layout_params(Some(&params))?;
        let (workspace,top,side)={let dp=profile.layout();(dp.workspace_padding,dp.all_apps_top_padding,dp.all_apps_left_right_margin)};
        if profile.is_vertical_bar_layout(){view.set_padding([workspace[0],0,workspace[2],0])?;}
        else{let top=if self.is_search_bar_on_bottom(view)?&&!profile.is_tablet{top.wrapping_add(self.dimension(crate::r::DIMEN_ALL_APPS_ADDITIONAL_TOP_PADDING_FLOATING_SEARCH,view)?)}else{top};view.set_padding([side,top,side,0])?;}
        crate::insettable_frame_layout::InsettableFrameLayout::dispatch_insets(view,insets)
    }
    fn apply_adapter_paddings(&self,profile:&Arc<crate::device_profile::DeviceProfile>)->Result<(),CallbackFailure>{
        let insets=self.insets.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.values()?;
        let bottom=insets[3].max(self.nav_height.get());let side=profile.layout().all_apps_left_right_padding;
        for kind in [MAIN,WORK,SEARCH]{let holder=self.holder(kind)?;let mut rect=holder.padding.values()?;
            rect[3]=bottom;rect[0]=side;rect[2]=side;holder.padding.set(rect)?;holder.apply_padding(self)?;}Ok(())
    }
    fn dispatch_insets(&self,view:&View,insets:Option<&WindowInsetsValue>)->Result<Option<WindowInsetsValue>,CallbackFailure>{
        let value=insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let original=native_context_sdk::WindowInsets::borrowed(value);
        if crate::utilities::Utilities::get()?.atleast_q{self.nav_height.set(original.get_insets(64).map_err(|error|error.into_callback_failure())?.values()[3]);}
        else{return Err(crate::boundary("pre-Q Launcher stable navigation inset getter has no API34 selector"));}
        self.apply_adapter_paddings(&self.activity_in_source(view)?.as_ref().device_profile()?)?;
        view.dispatch_apply_window_insets_super(insets)
    }
    pub unsafe fn on_clear_search_result(&self,source:&View)->Result<(),CallbackFailure>{
        self.main_adapter_provider()?.clear_highlighted_item();
        self.animate_to_search_state(false)?;unsafe { self.rebind_adapters(false,source) }
    }
    fn animate_to_search_state(&self,search:bool)->Result<(),CallbackFailure>{
        let controller=self.transition.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !controller.is_running()&&search==self.searching.get(){return Ok(());}
        controller.require_active_transition()
    }
    unsafe fn on_apps_updated(&self,source:&View)->Result<(),CallbackFailure>{
        let work=self.work_manager()?;let apps=self.with_apps_store(|store|Ok(store.apps()))?;self.has_work.set(apps.iter().any(|app|work.matches(app)));
        if !self.searching.get(){unsafe { self.rebind_adapters(false,source) }?;if self.has_work.get(){work.reset()?;}}
        self.activity_in_source(source)?.stats_log_manager()?.log_all_apps_count(apps.len() as i32)
    }
    pub fn update_header_scroll(&self,offset:i32,source:&View)->Result<(),CallbackFailure>{
        // Ordinary initial RV has no scroll, but this method still computes
        // the original colors from the real offset/threshold/header state.
        let alpha=with_field(&self.search_container, |view| view.view().alpha())?;let ratio=crate::utilities::Utilities::bound_to_range(offset as f32/self.header_threshold.get(),0.0,1.0)?;
        let blended=native_androidx_core::color_utils::blend_argb(self.scrim_color.get(),self.header_protection_color.get(),ratio);
        let color=native_androidx_core::color_utils::set_alpha_component(blended,(alpha*255.0)as i32)?;
        let tabs = self.header(source)?.fields().peripheral_protection_height()?;
        let snapped = self.header(source)?.fields().snapped_scroll_y();
        let tabs_alpha=if tabs==0{0}else{(crate::utilities::Utilities::bound_to_range(offset.wrapping_add(snapped) as f32/self.header_threshold.get(),0.0,1.0)?*255.0)as i32};
        if color!=self.header_color.get()||tabs_alpha!=self.tabs_alpha.get(){self.header_color.set(color);self.tabs_alpha.set(tabs_alpha);
            let scrim = self.scrim.borrow().clone();
            match scrim {
                Some(scrim) => scrim.rooted()?.view().invalidate()?,
                None => source.invalidate()?,
            }
        }
        // This concrete SearchUiManager inherits the original no-op background
        // methods. Computing their input remains before the real empty call.
        self.search_manager(source)?;
        let _background = offset == 0 && !self.searching.get();
        Ok(())
    }

    /// The original AppsView drawing facet over the same hierarchy and Paint/Path.
    pub(crate) unsafe fn draw_on_scrim_with_scale(&self, source: &View, canvas: &native_canvas_sdk::Canvas,
        scale: f32) -> Result<(), CallbackFailure> {
        let panel = root_field(&self.bottom_sheet_background)?;
        let panel = panel.view();
        let has_bottom_sheet = panel.visibility()? == 0;
        let parent = panel.parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .as_view()?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let bounds = panel.bounds()?;
        let source_bounds = source.bounds()?;
        let horizontal_offset = (1.0 - scale) * (bounds[2] - bounds[0]) as f32 / 2.0;
        let vertical_offset = (1.0 - scale)
            * ((bounds[3] - bounds[1]) - (source_bounds[3] - source_bounds[1]) / 2) as f32;
        let left = bounds[0] as f32 + horizontal_offset;
        let right = bounds[2] as f32 - horizontal_offset;
        let top = bounds[1] as f32 + parent.view().translation_y()?;
        let scaled_top = top + vertical_offset;
        let mut paint_slot = self.header_paint.borrow_mut();
        let paint = paint_slot.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if has_bottom_sheet {
            paint.set_color(self.background_color.get());
            paint.set_alpha((255.0 * self.bottom_alpha.get()) as i32)?;
            unsafe { self.draw_rounded_scrim(canvas, paint, [left, scaled_top, right, bounds[3] as f32]) }?;
        }
        let alpha = source.alpha()?;
        let header_color = self.header_color.get();
        paint.set_color(header_color);
        paint.set_alpha((alpha * (header_color >> 24) as f32) as i32)?;
        if paint.color() == self.scrim_color.get() || paint.color() == 0 {
            return Ok(());
        }
        let (header_top, clip_top, tab_height) = {
            let header = self.header(source)?;
            (header.view().bounds()?[1], header.fields().clip_top()?,
                header.fields().peripheral_protection_height()?)
        };
        let visible = if has_bottom_sheet { panel } else { source };
        let visible_bounds = visible.bounds()?;
        let bottom_offset = if self.is_search_bar_on_bottom(source)? {
            let launcher = self.activity_in_source(source)?;
            if launcher.device_profile()?.is_tablet { bounds[1] } else { 0 }
        } else {
            header_top
        };
        let bottom = (source.translation_y()? as i32 + clip_top + bottom_offset
            + visible.padding()?[1]) as f32;
        let (tab_left, tab_right, tab_top) = if has_bottom_sheet {
            let scaled_bottom = scaled_top + (bottom - top) * scale;
            let launcher = self.activity_in_source(source)?;
            if !crate::config::feature_flags::FeatureFlags::enable_floating_search_bar(
                launcher.application_context())? || self.using_tabs.get() {
                unsafe { self.draw_rounded_scrim(canvas, paint, [left, scaled_top, right, scaled_bottom]) }?;
            }
            (left, right, scaled_bottom)
        } else {
            let width = canvas.width()? as f32;
            let scaled_bottom = bottom * scale + (visible_bounds[3] - visible_bounds[1]) as f32
                * (1.0 - scale) / 2.0;
            canvas.draw_rect([0.0, 0.0, width, scaled_bottom], Some(paint))?;
            (0.0, width, scaled_bottom)
        };
        if self.tabs_alpha.get() > 0 && tab_height != 0 {
            paint.set_alpha((alpha * self.tabs_alpha.get() as f32) as i32)?;
            canvas.draw_rect([tab_left, tab_top, tab_right, tab_top + tab_height as f32 * scale],
                Some(paint))?;
        }
        Ok(())
    }

    unsafe fn draw_rounded_scrim(&self, canvas: &native_canvas_sdk::Canvas,
        paint: &native_graphics_paint_client::Paint, bounds: [f32; 4]) -> Result<(), CallbackFailure> {
        let path = self.path.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let radii = (*self.corner_radii.borrow()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.tmp_rect.set(bounds);
        path.reset()?;
        path.add_round_rect_radii(self.tmp_rect.get(), Some(&radii),
            Some(native_graphics_path_sdk::Direction::Clockwise))?;
        canvas.draw_path(Some(&path), Some(paint))
    }
}
struct StoreListener { view: ViewWeak<LauncherAllAppsContainerView> }
impl OnUpdateListener for StoreListener{
    fn on_apps_updated(&self) -> Result<(), CallbackFailure> {
        let apps = self.view.upgrade_on_owner()?;
        unsafe { apps.fields().on_apps_updated(apps.view()) }
    }
}
struct ContainerScroll { view: ViewWeak<LauncherAllAppsContainerView> }
impl OnScrollListener for ContainerScroll {
    fn on_scrolled(&self, rv: &ViewResult, _dx: i32, _dy: i32) -> Result<(), CallbackFailure> {
        let offset = all_apps_recycler_view::with_base(rv, |base| {
            base.recycler()?.compute_vertical_scroll_offset_in_source(rv.view())
        })?;
        let apps = self.view.upgrade(&rv.view().owner())?;
        apps.fields().update_header_scroll(offset, apps.view())
    }
}
struct ContainerFocus { view: ViewWeak<LauncherAllAppsContainerView> }
impl native_view_client::FocusAction for ContainerFocus {
    fn focus_changed(&self, view: &native_view_client::ScopedViewResult<'_>, focused: bool) -> Result<(), CallbackFailure> {
        if focused {
            let apps = self.view.upgrade(&view.view().owner())?;
            apps.fields().active_recycler_view()?.view().request_focus()?;
        }
        Ok(())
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

struct AllAppsCallbacks;

impl ViewOverrides<LauncherAllAppsContainerView> for AllAppsCallbacks {
    const CALLBACKS: ViewCallbacks<LauncherAllAppsContainerView> = ViewCallbacks {
        on_finish_inflate: Some(|entry| unsafe { entry.fields().finish_inflate(entry.view()) }),
        on_attached_to_window: Some(|entry| entry.fields().attached(entry.view())),
        on_detached_from_window: Some(|entry| entry.fields().detached(entry.view())),
        on_measure: Some(|entry, width, height| native_relative_layout_client::RelativeLayout::on_measure(entry.view(), width, height)),
        on_layout: Some(|entry, changed, l, t, r, b| native_relative_layout_client::RelativeLayout::on_layout(entry.view(), changed, [l,t,r,b])),
        dispatch_apply_window_insets: Some(|entry, insets| entry.fields().dispatch_insets(entry.view(), insets)),
        ..ViewCallbacks::INHERITED
    };
}
