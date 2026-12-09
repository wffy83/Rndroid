// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Launcher model callback facet over the SAME Launcher/Workspace.
//! The original model stores this actual callback strongly. Its field/source
//! child declaration retains the complete same Activity for every outward
//! array/queued origin; the adapter never transports or borrows Rc on MODEL.
use crate::{device_profile::DeviceProfile,launcher::Launcher,
    model::{bg_data_model::{Callbacks,FixedContainerItems,PackageUserToUidMap},
        data::item_info_ref::ItemInfoRef,string_cache::StringCache},
    util::{int_set::IntSet,runnable_list::RunnableList},
    workspace::{Workspace,pages::{ScreenOrder,screen_pair}}};
use native_activity_client::ActivitySource;
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewMember;
use std::{rc::Rc,sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}}};

/// The actual mWorkspace field, including its immutable same-object projection
/// to its original screen/page fields. UI and MODEL read this SAME field slot;
/// there is no separately maintained screen-order/readiness cache.
#[derive(Clone)]
pub struct WorkspaceField {
    pub view: ViewMember<Workspace>,
    pub screen_order: Arc<ScreenOrder>,
}
/// These ARE Launcher's original fields, not a cross-thread cache of UI state.
/// Lifecycle/UI setters and the MODEL callback use these same allocations.
pub struct BindingFields{
    pub workspace_loading:AtomicBool,
    pub pages_to_bind_synchronously:Mutex<IntSet>,
    pub synchronously_bound_pages:Mutex<IntSet>,
    pub device_profile:Mutex<Option<Arc<DeviceProfile>>>,
    pub workspace:Mutex<Option<WorkspaceField>>,
    // Original Launcher.mStringCache, also assigned directly on MODEL by
    // UnifiedWorkspaceBinder. This is its only slot, not a UI-side mirror.
    string_cache:Mutex<Option<StringCache>>,
}
impl BindingFields{
    pub fn new()->Arc<Self>{Arc::new(Self{workspace_loading:AtomicBool::new(true),
        pages_to_bind_synchronously:Mutex::new(IntSet::new()),
            synchronously_bound_pages:Mutex::new(IntSet::new()),device_profile:Mutex::new(None),
            workspace:Mutex::new(None),string_cache:Mutex::new(None)})}
    pub(super) fn bind_string_cache(&self,cache:StringCache){
        let retired={let mut current=self.string_cache.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);current.replace(cache)};
        drop(retired);
    }
    fn visible_pages(&self)->Result<IntSet,CallbackFailure>{
        let requested=self.pages_to_bind_synchronously.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if !requested.is_empty(){Ok(requested)}
        else if !self.workspace_loading.load(Ordering::SeqCst){
            let workspace=self.workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            workspace.screen_order.current_page_screen_ids()
        }else{Ok(self.synchronously_bound_pages.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone())}
    }
}
pub struct LauncherCallbacks{
    source:ActivitySource,
    original:usize,
    fields:Arc<BindingFields>,
}
impl LauncherCallbacks{
    /// Same original `this` callback, also stored by ModelWriter's constructor
    /// BEFORE setupViews. Registration in the Model strong list still happens
    /// at the original later addCallbacksAndLoad point, never early as readiness.
    pub fn new_for_launcher(activity:&Rc<Launcher>,fields:Arc<BindingFields>)
        ->Result<Arc<dyn Callbacks>,CallbackFailure>{
        Ok(Arc::new(Self{source:activity.activity_source()?,original:Rc::as_ptr(activity) as usize,fields}))
    }

    fn with_launcher<R>(&self,call:impl FnOnce(&Launcher)->Result<R,CallbackFailure>)
        ->Result<R,CallbackFailure>{
        let _source=self.source.rooted()?;
        // Only the original MAIN callback methods enter here. MODEL's page
        // getter and StringCache assignment below never enter this path or
        // borrow a View/Launcher Rc.
        let result=if native_handler_runtime::Looper::is_current_main_thread(){
            // Source is the constructor projection of this SAME original
            // factory Rc. It owns that component through this invocation; no
            // Rc retain/drop or payload borrow occurs on the MODEL path below.
            unsafe{call(&*(self.original as *const Launcher))}
        }else{Err(CallbackFailure::new(NotOriginalLauncher))};
        result
    }
}
impl Callbacks for LauncherCallbacks{
    fn activity_source(&self) -> Result<native_application_abi::SharedReference, CallbackFailure> { self.source.rooted_shared() }
    fn get_pages_to_bind_synchronously(&self,ordered_screen_ids:&[i32])->Result<Option<IntSet>,CallbackFailure>{
        let visible=self.fields.visible_pages()?;
        let mut result=IntSet::new();
        if visible.is_empty(){return Ok(Some(result));}
        let first=visible.values()[0];let pair=screen_pair(first);
        let profile=self.fields.device_profile.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if ordered_screen_ids.contains(&first){
            result.add(first);
            if profile.is_two_panels&&ordered_screen_ids.contains(&pair){result.add(pair);}
        }else if profile.invariant_profile()?.supported_profiles()?.iter().any(|profile|profile.is_two_panels)
            &&ordered_screen_ids.contains(&pair){result.add(pair);}
        Ok(Some(result))
    }
    fn clear_pending_binds(&self)->Result<(),CallbackFailure>{self.with_launcher(Launcher::clear_pending_binds)}
    fn start_binding(&self)->Result<(),CallbackFailure>{self.with_launcher(Launcher::start_binding)}
    fn bind_screens(&self,ids:&[i32])->Result<(),CallbackFailure>{self.with_launcher(|launcher|launcher.bind_screens(ids))}
    fn bind_items(&self,items:&[ItemInfoRef],animate:bool)->Result<(),CallbackFailure>{
        self.with_launcher(|launcher|launcher.bind_items(items,animate))
    }
    fn finish_binding_items(&self,pages:&IntSet)->Result<(),CallbackFailure>{
        self.with_launcher(|launcher|launcher.finish_binding_items(pages))
    }
    fn on_initial_bind_complete(&self,pages:IntSet,tasks:Rc<RunnableList>,count:i32,sync:bool)->Result<(),CallbackFailure>{
        self.with_launcher(|launcher|launcher.on_initial_bind_complete(pages,tasks,count,sync))
    }
    fn bind_extra_container_items(&self,items:&FixedContainerItems)->Result<(),CallbackFailure>{
        self.with_launcher(|launcher|launcher.bind_extra_container_items(items))
    }
    fn bind_all_applications(&self,apps:&crate::model::bg_data_model::AppInfoArray,flags:i32,uids:&PackageUserToUidMap)->Result<(),CallbackFailure>{
        self.with_launcher(|launcher|launcher.bind_all_applications(apps,flags,uids))
    }
    fn bind_string_cache(&self,cache:StringCache)->Result<(),CallbackFailure>{
        // MODEL owns these resident fields directly; this store neither borrows
        // the MAIN Activity nor dereferences the callback's raw Launcher address.
        self.fields.bind_string_cache(cache);Ok(())
    }
    fn bind_all_widgets(&self,widgets:&crate::model::widgets_model::WidgetsList)->Result<(),CallbackFailure>{
        self.with_launcher(|launcher|launcher.bind_all_widgets(widgets))
    }
    fn bind_deep_shortcut_map(&self,shortcuts:&crate::model::bg_data_model::DeepShortcutMap)->Result<(),CallbackFailure>{
        self.with_launcher(|launcher|launcher.bind_deep_shortcut_map(shortcuts))
    }
}
#[derive(Debug)]
struct NotOriginalLauncher;
impl std::fmt::Display for NotOriginalLauncher{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("Launcher model UI callback invoked outside its original MAIN owner")
    }
}
impl std::error::Error for NotOriginalLauncher{}
