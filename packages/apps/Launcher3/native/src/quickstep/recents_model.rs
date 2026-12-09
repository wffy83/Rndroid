// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RecentsModel INSTANCE, static executor, cold caches and listeners.
//! Class-static roots belong to the original Application image; no mother View
//! roots are used as a singleton origin and construction never reloads tasks.
use super::{recents_executor::RecentsExecutor,views::recents_view::model_callbacks::RecentsCallbacks,
    recent_tasks_list::{RecentTasksList, TaskCallback, TaskFilter},task_icon_cache::{TaskIconCache,TaskIconCacheReference},task_thumbnail_cache::TaskThumbnailCache};
use crate::{icons::icon_provider::{IconProvider,IconChangeListener},
    util::main_thread_initialized_object::MainThreadInitializedObject,
    systemui::shared::system::task_stack_change_listeners::{Listener,MainDispatch,TaskStackChangeListener}};
use native_systemui_shared::listener_list::{ListenerError, ListenerList, Traversal};
use native_application_abi::{Reference,SourceBinding};
use native_application_client::{ApplicationContext,InwardApplicationContext};
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_view_client::ConstructorContext;
use native_systemui_shared::thumbnail_data::ThumbnailData;
use std::{ffi::c_void,sync::{Arc,Mutex,Weak}};
type Result<T>=std::result::Result<T,CallbackFailure>;
/// Original static fields: INSTANCE's empty slot is created before the shared
/// executor. Active use initializes the executor even on an INSTANCE cache hit.
pub struct ClassStatics{instance:Arc<MainThreadInitializedObject<RecentsModel>>,initialization:Monitor,executor:Mutex<Option<Arc<RecentsExecutor>>>}
impl ClassStatics{
    pub fn new()->Self{Self{instance:Arc::new(MainThreadInitializedObject::new(RecentsModel::new)),initialization:Monitor::new(),executor:Mutex::new(None)}}
    fn initialize(&self,source:&SourceBinding)->Result<Arc<RecentsExecutor>>{let _init=self.initialization.enter();
        if let Some(value)=self.executor.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(){return Ok(value);}
        let value=RecentsExecutor::new(source)?;
        let old=self.executor.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(value.clone());drop(old);Ok(value)
    }
}
pub struct RecentsModel{
    callbacks:ListenerList<RecentsCallbacks>,context:InwardApplicationContext,same:Weak<Self>,
    task_list:once_cell::sync::OnceCell<Arc<RecentTasksList>>,
    icon_cache:once_cell::sync::OnceCell<Arc<TaskIconCache>>,
    thumbnail_cache:once_cell::sync::OnceCell<Arc<TaskThumbnailCache>>,
}
impl RecentsModel{
    /// Original INSTANCE.get(incoming). A cached hit does not evaluate
    /// incoming.getApplicationContext or replace it with currentApplication.
    pub fn get(context:&ConstructorContext)->Result<Arc<Self>>{
        let statics=crate::image::class_fields()?;let binding=statics.application_source_binding()?;
        statics.recents_model_fields.initialize(&binding)?;
        if let Some(value)=statics.recents_model_fields.instance.get_no_create(){return Ok(value);}
        let issued=context.application_context()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let application=ApplicationContext::from(issued).into_inward(&binding)?;
        statics.recents_model_fields.instance.get(&application)
    }
    pub fn get_from_application(context:&InwardApplicationContext)->Result<Arc<Self>>{
        let statics=crate::image::class_fields()?;statics.recents_model_fields.initialize(context.source_binding())?;
        statics.recents_model_fields.instance.get(context)
    }
    fn new(context:InwardApplicationContext)->Result<Arc<Self>>{
        let statics=crate::image::class_fields()?;let executor=statics.recents_model_fields.initialize(context.source_binding())?;
        // mThumbnailChangeListeners initializes BEFORE mContext assignment.
        let callbacks = ListenerList::default();
        let this=Arc::new_cyclic(|same|Self{callbacks,context:context.clone(),same:same.clone(),
            task_list:once_cell::sync::OnceCell::new(),icon_cache:once_cell::sync::OnceCell::new(),thumbnail_cache:once_cell::sync::OnceCell::new()});
        // Java `new RecentTasksList` initializes its INVALID_RESULT before
        // evaluating MAIN_EXECUTOR, Keyguard getter and SystemUiProxy arguments.
        RecentTasksList::initialize_class()?;
        let main=statics.executors(&context)?.main.clone();
        let application=context.rooted()?;let original=Context::from(&application);
        let keyguard=original.keyguard_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
        let proxy=statics.system_ui_proxy(&context)?;
        let list=RecentTasksList::new(&context,main.clone(),keyguard,&proxy)?;
        this.task_list.set(list).unwrap_or_else(|_|unreachable!("same final mTaskList"));
        let provider=Arc::new(IconProvider::new(context.clone())?);
        let icon_cache=TaskIconCache::new_reference(&context,executor.clone(),provider.clone())?;
        this.icon_cache.set(icon_cache.inward()).unwrap_or_else(|_|unreachable!("same final mIconCache"));
        // Updates the exact mutable field also owned by the existing Display
        // registration. A later constructor failure does NOT unregister it.
        icon_cache.register_task_visuals_change_listener(Some(this.clone()));
        let thumbnail_cache=TaskThumbnailCache::new(&context,executor)?;
        this.thumbnail_cache.set(thumbnail_cache).unwrap_or_else(|_|unreachable!("same final mThumbnailCache"));
        let listener=Listener::new(this.clone(),Arc::as_ptr(&this) as usize);
        crate::systemui::shared::system::task_stack_change_listeners::get_instance()?.register_listener(Some(&listener))?;
        // Original ignores this SafeCloseable. Dropping a wrapper must not
        // unregister the receiver or erase a successful registration prefix.
        let _ignored=provider.register_icon_change_listener(this.clone(),main.handler())?;
        Ok(this)
    }
    pub fn thumbnail_cache(&self)->Result<Arc<TaskThumbnailCache>>{self.thumbnail_cache.get().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    pub fn icon_cache(&self)->Result<TaskIconCacheReference>{self.required_icon()?.outward()}
    fn required_icon(&self)->Result<Arc<TaskIconCache>>{self.icon_cache.get().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    pub fn add_thumbnail_change_listener(&self, listener: Option<&Arc<RecentsCallbacks>>) -> Result<()> {
        self.callbacks.add(listener.map(|listener| (listener.original_identity() as u64, listener.clone())))
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())
    }
    pub fn remove_thumbnail_change_listener(&self, listener: Option<&Arc<RecentsCallbacks>>) {
        self.callbacks.remove(listener.map(|listener| listener.original_identity() as u64));
    }
    fn task_list(&self) -> Result<&Arc<RecentTasksList>> {
        self.task_list.get().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub fn get_tasks(&self, callback: Option<TaskCallback>, filter: TaskFilter) -> Result<i32> {
        self.task_list()?.get_tasks(false, callback, filter)
    }
    pub fn get_task_keys(&self, maximum: i32, callback: TaskCallback) -> Result<()> {
        self.task_list()?.get_task_keys(maximum, callback)
    }
    pub fn is_task_removed(&self, id: i32,
        callback: Arc<dyn Fn(bool) -> Result<()> + Send + Sync>, filter: TaskFilter) -> Result<()> {
        self.invalidate_recent_tasks()?;
        let list = self.task_list()?;
        list.get_tasks(true, Some(Arc::new(move |groups| {
            let present = groups.iter().any(|group| {
                group.tasks.as_ref().into_iter().flatten().flatten()
                    .any(|task| task.task_info().task_id() == id)
            });
            callback(!present)
        })), filter)?;
        Ok(())
    }
    pub fn invalidate_recent_tasks(&self) -> Result<()> {
        self.task_list()?.on_recent_tasks_changed()
    }
    pub fn is_task_list_valid(&self,id:i32)->Result<bool>{Ok(self.task_list.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_task_list_valid(id))}
    pub fn is_loading_tasks_in_background(&self)->Result<bool>{Ok(self.task_list.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_loading_tasks_in_background())}
    pub fn on_trim_memory(&self,level:i32)->Result<()>{
        if level==20{self.thumbnail_cache()?.high_res_loading_state().set_visible(false)?;}
        if level==15{self.thumbnail_cache()?.clear()?;self.required_icon()?.clear_cache()?;}Ok(())
    }
    pub fn on_task_icon_changed(&self,id:i32)->Result<()>{self.callbacks.visit(Traversal::FailFast, ListenerError::into_callback_failure, |listener| listener.task_icon_changed(id))}
    fn outward(&self)->Result<Reference>{
        let this=self.same.upgrade().ok_or_else(||crate::boundary("same RecentsModel allocation retired"))?;
        let application=self.context.rooted()?.application_reference();
        Ok(unsafe { Reference::from_raw_parts(Arc::into_raw(Arc::new(ModelRoot{_model:this,_application:application})).cast(),retain_root,release_root) })
    }
}
impl TaskStackChangeListener for RecentsModel{
    fn on_task_snapshot_changed(&self, _main: &MainDispatch, id: i32, snapshot: &Arc<ThumbnailData>) -> Result<bool> {
        self.thumbnail_cache()?.update_task_snapshot(id, snapshot)?;
        self.callbacks.visit(Traversal::Reverse, ListenerError::into_callback_failure, |listener| listener.task_thumbnail_changed(id, snapshot))?;
        Ok(true)
    }
    fn on_task_stack_changed_background(&self) -> Result<()> {
        let cache = self.thumbnail_cache()?;
        if !cache.is_preloading_enabled() {
            return Ok(());
        }
        // Both Process.myUserHandle().getIdentifier() and the first check in
        // TaskUtils.checkCurrentOrManagedUserId are this process's user ID.
        let running = native_systemui_shared::activity_manager_wrapper::running_task()?;
        let running_id = running.as_ref().map(|task| task.task_id());
        self.task_list()?.get_task_keys(cache.cache_size(), Arc::new(move |groups| {
            if !cache.is_preloading_enabled() { return Ok(()); }
            for group in groups {
                let tasks = group.tasks.as_deref().unwrap_or_default();
                if tasks.iter().flatten().any(|task| Some(task.task_info().task_id()) == running_id) {
                    continue;
                }
                for task in tasks.iter().flatten() {
                    let key = super::util::task_key_lru_cache::CacheKey::from_task(task.task_info());
                    // The short-lived task-key result has no bound thumbnail;
                    // the actual data is retained by this same cache.
                    cache.preload(key)?;
                }
            }
            Ok(())
        }))
    }
    fn on_task_removed(&self, _main: &MainDispatch, id:i32)->Result<()>{
        // Original constructs this real Intent/TaskKey before either cache
        // operation; removing a cache miss must not skip that constructor.
        let intent=native_intent_sdk::Intent::new()?;
        let stub=native_systemui_shared::task::TaskKey::new(id,0,Some(intent),None,0,0);
        let thumbnails = self.thumbnail_cache()?.remove(&stub);
        let icons = self.required_icon()?.remove(&stub);
        let task_keys = self.invalidate_recent_tasks();
        thumbnails.and(icons).and(task_keys)
    }
}
impl IconChangeListener for RecentsModel{
    fn original_root(&self)->Result<Reference>{self.outward()}
    fn on_app_icon_changed(&self,package:&[u16],user:i32)->Result<()>{
        self.required_icon()?.invalidate_cache_entries(package,user)?;
        self.callbacks.visit(Traversal::Reverse, ListenerError::into_callback_failure, |listener| listener.task_package_icon_changed(package, user))
    }
    fn on_system_icon_state_changed(&self,_state:&[u16])->Result<()>{self.required_icon()?.clear_cache()}
}
struct ModelRoot{_model:Arc<RecentsModel>,_application:Reference}
// API: C:android.content.BroadcastReceiver#<init>()
unsafe extern "C" fn retain_root(data:*const c_void){unsafe { Arc::increment_strong_count(data.cast::<ModelRoot>()) };}
// API: C:android.content.BroadcastReceiver#<init>()
unsafe extern "C" fn release_root(data:*const c_void){drop(unsafe { Arc::from_raw(data.cast::<ModelRoot>()) });}
