// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ActivityAllAppsContainerView.AdapterHolder and setup order. The
//! holder's original inner-class outer field uses the SAME container backedge.
use super::{alphabetical_apps_list::{AlphabeticalAppsList,ItemFilter},
    all_apps_grid_adapter::AllAppsGridAdapter,
    all_apps_recycler_view::{self, RecyclerFields, RecyclerMember},
    launcher_all_apps_container_view::LauncherAllAppsContainerView,
    search::default_search_adapter_provider::DefaultSearchAdapterProvider};
use crate::launcher::Launcher;
use native_handler_runtime::CallbackFailure;
use native_view_client::{View, ViewResult};
use native_layout_inflater_client::LayoutInflaterResident;
use std::{cell::RefCell,rc::Rc};
pub const MAIN:i32=0;pub const WORK:i32=1;pub const SEARCH:i32=2;
pub struct AdapterHolder {
    pub kind:i32,pub apps:Rc<AlphabeticalAppsList>,pub adapter:Rc<AllAppsGridAdapter>,
    pub layout:native_androidx_recyclerview::layout_manager::LayoutManagerObject,
    pub padding:native_rect_client::Rect,rv:RefCell<Option<RecyclerMember>>,
}
impl AdapterHolder {
    pub fn new(kind:i32,apps:Rc<AlphabeticalAppsList>,container:&ViewResult,
        activity:&Rc<Launcher>,provider:Rc<DefaultSearchAdapterProvider>)->Result<Rc<Self>,CallbackFailure>{
        let padding=native_rect_client::Rect::new()?;
        // An inward field owns the original inflater data, not a Context root
        // back into its own UI. Actual inflation accepts that SAME Context.
        let inflater=LayoutInflaterResident::from_context(&container.view().context()?)?;
        let (adapter, layout) = AllAppsGridAdapter::new(activity, inflater, apps.clone(), provider)?;
        let callback:Rc<dyn native_androidx_recyclerview::batching_list_update_callback::ListUpdateCallback>=adapter.clone();
        apps.set_adapter(&callback);
        Ok(Rc::new(Self{kind,apps,adapter,layout,padding,rv:RefCell::new(None)}))
    }
    pub fn has_recycler_view(&self)->bool{self.rv.borrow().is_some()}
    pub fn recycler_view(&self)->Result<Option<ViewResult>,CallbackFailure>{
        let current=self.rv.borrow().clone();current.map(|view|view.rooted()).transpose()
    }
    /// Read the same actual member once; the returned use owns its selected
    /// View until synchronous work/error completes, without a field snapshot.
    pub fn with_recycler_view<T>(&self,
        call:impl FnOnce(Option<&ViewResult>)->Result<T,CallbackFailure>)->Result<T,CallbackFailure>{
        let current = self.recycler_view()?;
        call(current.as_ref())
    }

    pub(super) fn with_recycler_fields<R>(&self, source: &View,
        call: impl FnOnce(Option<(&RecyclerFields, &ViewResult)>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        let current = self.rv.borrow().clone();
        match current {
            Some(current) => current.with_fields(source, |base, view| call(Some((base, view)))),
            None => call(None),
        }
    }

    /// Keep this same Java argument and its typed member live through header setup.
    pub(super) fn capture_recycler(&self) -> Result<Option<(RecyclerMember, ViewResult)>, CallbackFailure> {
        let current = self.rv.borrow().clone();
        current.map(|member| {
            let view = member.rooted()?;
            Ok((member, view))
        }).transpose()
    }

    pub(super) fn clear_recycler(&self) {
        drop(self.rv.replace(None));
    }

    pub unsafe fn setup(&self,rv:&ViewResult,matcher:Option<ItemFilter>,container:&LauncherAllAppsContainerView,source:&native_view_client::View)->Result<(),CallbackFailure>{
        self.apps.update_item_filter(matcher)?;
        // Original assignment/checkcast follows the filter and precedes all
        // scrollbar/factory/layout/adapter setup calls.
        if let Some(view) = all_apps_recycler_view::ALL_APPS_CLASS.borrow(rv)? {
            drop(self.rv.replace(Some(RecyclerMember::Apps(view.member()))));
            return unsafe { self.setup_recycler(rv, &view.fields().base, container, source) };
        }
        if let Some(view) = all_apps_recycler_view::SEARCH_CLASS.borrow(rv)? {
            drop(self.rv.replace(Some(RecyclerMember::Search(view.member()))));
            return unsafe { self.setup_recycler(rv, &view.fields().base, container, source) };
        }
        Err(crate::boundary("same original AllApps/Search declaring class required"))
    }

    unsafe fn setup_recycler(&self, rv: &ViewResult, base: &RecyclerFields,
        container: &LauncherAllAppsContainerView, source: &View) -> Result<(), CallbackFailure> {
        container.bind_fast_scrollbar_in_source(rv, base)?;
        let factory = container.spring()?.create_edge_effect_factory();
        let recycler = base.recycler()?;
        unsafe { recycler.set_edge_effect_factory_in_source(Some(factory), rv.view()) }?;
        base.set_apps(self.apps.clone())?;
        recycler.set_layout_manager_in_source(Some(self.layout.clone()),rv.view())?;
        let adapter:Rc<dyn native_androidx_recyclerview::adapter::Adapter>=self.adapter.clone();
        recycler.set_adapter_in_source(Some(adapter),rv.view())?;
        recycler.set_has_fixed_size(true);unsafe { recycler.set_item_animator_none_in_source(rv.view()) }?;
        container.on_initialize_recycler_view(base)?;
        let activity=container.activity_in_source(source)?;
        let focused=crate::keyboard::focused_item_decorator::FocusedItemDecorator::new(rv,activity.application_context())?;
        let decoration=crate::keyboard::focused_item_decorator::FocusedItemDecorator::decoration(&focused);
        unsafe { recycler.add_item_decoration_in_source(&decoration,rv.view()) }?;
        self.adapter.base.set_icon_focus_listener(Some(focused.focus_listener()));
        self.apply_padding(container)
    }
    pub fn apply_padding(&self,container:&LauncherAllAppsContainerView)->Result<(),CallbackFailure>{
        // Reread CURRENT mRecyclerView after preceding setup callbacks.
        self.with_recycler_view(|rv|match rv{Some(rv)=>self.apply_padding_to(container,rv),None=>Ok(())})
    }
    fn apply_padding_to(&self,container:&LauncherAllAppsContainerView,rv:&ViewResult)->Result<(),CallbackFailure>{
        let mut padding=self.padding.values()?;
        if self.kind==WORK&&container.work_manager()?.has_work_mode_switch(){
            return Err(crate::boundary("positive WorkModeSwitch height padding outside selected cold manager state"));
        }
        // bottomOffset is exactly zero when the real nullable switch is null.
        padding[3]=padding[3].wrapping_add(0);rv.view().set_padding(padding)
    }
}
