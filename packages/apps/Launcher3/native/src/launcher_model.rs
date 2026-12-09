// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherModel's constructor, callback array and loader scheduling.
//! The mLock/mCallbacksList monitors are distinct original Java locks. Native
//! storage loans never span UI callbacks, metadata preparation or task posting.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{launcher_app_state::LauncherAppState, model::{all_apps_list::AllAppsList,
    bg_data_model::{BgDataModel, Callbacks}, launcher_binder::LauncherBinder,
    loader_task::LoaderTask, model_db_controller::ModelDbController,
    model_delegate::ModelDelegate}};
use native_application_abi::{Reference, SharedReference};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::{ops::Deref, sync::{Arc, Mutex, MutexGuard, Weak}};
#[path = "launcher_model/callbacks.rs"]
mod package_callbacks;
#[path = "launcher_model/package_events.rs"]
mod package_events;

/// The original getCallbacks() strong array, including its exact old captured
/// View fields. Removing a later list entry cannot revoke this captured array.
pub struct CallbacksSnapshot {
    callbacks: Arc<Vec<Arc<dyn Callbacks>>>,
    // Explicit hold of each callback's Activity for this independent loader or
    // MODEL task, as Java's strong callbacks array does. LAST: every callback
    // destructor returns before these roots.
    _sources: Vec<SharedReference>,
}
impl Deref for CallbacksSnapshot {
    type Target = [Arc<dyn Callbacks>];
    fn deref(&self) -> &Self::Target { self.callbacks.as_slice() }
}
impl CallbacksSnapshot {
    fn single(callbacks: Arc<dyn Callbacks>) -> Result<Arc<Self>, CallbackFailure> {
        let source = callbacks.activity_source()?;
        Ok(Arc::new(Self { callbacks: Arc::new(vec![callbacks]), _sources: vec![source] }))
    }
}

pub struct LauncherModel {
    // Original inward mApp relation. An active API or queued MODEL/UI task
    // roots the same Application/class-static graph, not another AppState.
    app: Weak<LauncherAppState>,
    context: InwardApplicationContext,
    db_controller: Arc<ModelDbController>,
    monitor: Monitor,
    loader: Mutex<LoaderState>,
    callbacks_monitor: Monitor,
    callbacks: Mutex<Arc<Vec<Arc<dyn Callbacks>>>>,
    bg_all_apps: Arc<Mutex<AllAppsList>>,
    bg_data_model: Arc<BgDataModel>,
    delegate: Arc<ModelDelegate>,
    data_validation_check: crate::util::looper_executor::Runnable,
}
#[derive(Default)]
struct LoaderState {
    task: Option<Arc<LoaderTask>>,
    is_loader_task_running: bool,
    model_loaded: bool,
    model_destroyed: bool,
}
impl LauncherModel {
    pub fn new(context: InwardApplicationContext, app: Weak<LauncherAppState>,
        icon_cache: Arc<crate::icons::icon_cache::IconCache>,
        app_filter: crate::app_filter::AppFilter, is_primary_instance: bool)
        -> Result<Arc<Self>, CallbackFailure> {
        // The original field declarations precede the constructor body.
        let bg_data_model = Arc::new(BgDataModel::new()?);
        let db_controller = ModelDbController::new(context.clone());
        let bg_all_apps = Arc::new(Mutex::new(AllAppsList::new(icon_cache, app_filter)?));
        let delegate = ModelDelegate::new_instance(&context, app.clone(),
            bg_all_apps.clone(), bg_data_model.clone(), is_primary_instance)?;
        Ok(Arc::new_cyclic(|same:&Weak<Self>|Self { app, context, db_controller, monitor: Monitor::new(),
            loader: Mutex::new(LoaderState::default()), callbacks_monitor: Monitor::new(),
            callbacks: Mutex::new(Arc::new(Vec::with_capacity(1))),
            bg_all_apps, bg_data_model, delegate,
            data_validation_check:{let same=same.clone();crate::util::looper_executor::Runnable::new(move||{
                let model=same.upgrade().ok_or_else(||crate::boundary("queued original Model validation lost its same Application field"))?;
                // Original Runnable tests mModelLoaded only, not the stronger
                // public isModelLoaded() predicate (loader/destroyed checks).
                let loaded=lock(&model.loader).model_loaded;
                if loaded{model.delegate.validate_data()?;}Ok(())
            })}, }))
    }
    pub fn validate_model_data_on_resume(&self)->Result<(),CallbackFailure>{
        let application=self.context.rooted()?;
        let source=application.shared_application_reference();
        let result=(||{
            let executor=self.original_app()?.executors()?.model.clone();
            // SAME final Runnable/token for remove and post. post always
            // queues on MODEL and retains the original Application to RETURN.
            self.data_validation_check.remove_from(executor.handler());
            executor.post(self.data_validation_check.clone(),&source)
        })();result
    }
    pub fn model_db_controller(&self) -> &Arc<ModelDbController> { &self.db_controller }
    pub fn get_writer(self: &Arc<Self>, has_vertical_hotseat: bool, verify_changes: bool,
        cell_pos_mapper: Arc<crate::celllayout::cell_pos_mapper::CellPosMapper>,
        owner: Option<Arc<dyn Callbacks>>)
        -> Result<Arc<crate::model::model_writer::ModelWriter>, CallbackFailure> {
        crate::model::model_writer::ModelWriter::new(self.context.clone(), self,
            self.bg_data_model.clone(), has_vertical_hotseat, verify_changes,
            cell_pos_mapper, owner)
    }
    pub fn model_delegate(&self) -> &Arc<ModelDelegate> { &self.delegate }
    pub fn data_model(&self) -> &Arc<BgDataModel> { &self.bg_data_model }
    pub(crate) fn all_apps(&self)->&Arc<Mutex<AllAppsList>>{&self.bg_all_apps}
    /// Same inward Application image for original value fields, not an extra
    /// Android API lookup or an outward Application/Activity strong root.
    pub(crate) fn original_code(&self)->Reference{self.context.source_binding().reference().clone()}
    pub(crate) fn original_app(&self)->Result<Arc<LauncherAppState>,CallbackFailure>{
        self.app.upgrade().ok_or_else(||CallbackFailure::new(UnpairedAppStateBackedge))
    }
    pub fn on_package_icons_updated(self:&Arc<Self>,packages:crate::icons::icon_cache_update_handler::UpdatedPackages,
        user:i32)->Result<(),CallbackFailure>{
        // Original enqueueModelUpdateTask first checks the plain destroyed
        // field, then initializes task fields and executes on MODEL.
        if lock(&self.loader).model_destroyed{return Ok(());}
        let app=self.original_app()?;
        let application=self.context.rooted()?;
        let source=application.shared_application_reference();
        let model=self.clone();
        let task=crate::model::cache_data_updated_task::CacheDataUpdatedTask{user,packages};
        app.executors()?.model.execute(crate::util::looper_executor::Runnable::new(move||{
            if !model.is_model_loaded(){return Ok(());}
            task.execute(&model)
        }),&source)
    }
    pub(crate) fn schedule_callback_task(&self,task:Arc<dyn Fn(&dyn Callbacks)->Result<(),CallbackFailure>+Send+Sync>)
        ->Result<(),CallbackFailure>{
        let callbacks=self.get_callbacks()?;
        let app=self.original_app()?;
        for callback in callbacks.iter(){
            let source=callback.activity_source()?;
            let callback=callback.clone();let task=task.clone();
            app.executors()?.main.execute(crate::util::looper_executor::Runnable::new(move||task(callback.as_ref())),&source)?;
        }
        Ok(())
    }
    pub fn on_widget_labels_updated(self:&Arc<Self>,packages:crate::icons::icon_cache_update_handler::UpdatedPackages,
        user:i32)->Result<(),CallbackFailure>{
        if lock(&self.loader).model_destroyed{return Ok(());}
        let app=self.original_app()?;
        let application=self.context.rooted()?;
        let source=application.shared_application_reference();
        let model=self.clone();
        app.executors()?.model.execute(crate::util::looper_executor::Runnable::new(move||{
            if !model.is_model_loaded(){return Ok(());}
            let app=model.original_app()?;
            model.bg_data_model.widgets_model().on_package_icons_updated(&packages,user,&app)?;
            let widgets=model.bg_data_model.widgets_model().get_widgets_list_for_picker(app.application_context())?;
            model.schedule_callback_task(Arc::new(move|callbacks|callbacks.bind_all_widgets(&widgets)))
        }),&source)
    }
    pub fn widgets_refresh_callback(self:&Arc<Self>)->crate::widget::custom::custom_widget_manager::WidgetRefreshCallback{
        let model=self.clone();
        Arc::new(move|package|model.refresh_and_bind_widgets_and_shortcuts(package))
    }
    pub fn refresh_and_bind_widgets_and_shortcuts(self:&Arc<Self>,package:Option<crate::model::bg_data_model::PackageUserKey>)
        ->Result<(),CallbackFailure>{
        if lock(&self.loader).model_destroyed{return Ok(());}
        let app=self.original_app()?;
        let application=self.context.rooted()?;
        let source=application.shared_application_reference();
        let model=self.clone();
        app.executors()?.model.execute(crate::util::looper_executor::Runnable::new(move||{
            if !model.is_model_loaded(){return Ok(());}
            let app=model.original_app()?;
            model.bg_data_model.widgets_model().update(&app,package.as_ref())?;
            let widgets=model.bg_data_model.widgets_model().get_widgets_list_for_picker(app.application_context())?;
            model.schedule_callback_task(Arc::new(move|callbacks|callbacks.bind_all_widgets(&widgets)))
        }),&source)
    }
    pub fn is_model_loaded(&self) -> bool {
        let _monitor = self.monitor.enter();
        let loader = lock(&self.loader);
        loader.model_loaded && loader.task.is_none() && !loader.model_destroyed
    }
    pub fn has_callbacks(&self) -> bool {
        let _monitor = self.callbacks_monitor.enter();
        !lock(&self.callbacks).is_empty()
    }
    pub fn get_callbacks(&self) -> Result<Arc<CallbacksSnapshot>, CallbackFailure> {
        let _monitor = self.callbacks_monitor.enter();
        let callbacks = lock(&self.callbacks).clone();
        let mut sources = Vec::new();
        sources.try_reserve_exact(callbacks.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for callback in callbacks.iter() { sources.push(callback.activity_source()?); }
        Ok(Arc::new(CallbacksSnapshot { callbacks, _sources: sources }))
    }
    pub fn add_callbacks(&self, callbacks: Arc<dyn Callbacks>) -> Result<(), CallbackFailure> {
        assert_ui_thread()?;
        let _monitor = self.callbacks_monitor.enter();
        self.change_callbacks(|current| {
            let mut next = current.to_vec();
            next.push(callbacks.clone());
            Some(next)
        })?;
        Ok(())
    }
    pub fn add_callbacks_and_load(self: &Arc<Self>, callbacks: Arc<dyn Callbacks>)
        -> Result<bool, CallbackFailure> {
        let _monitor = self.monitor.enter();
        self.add_callbacks(callbacks.clone())?;
        self.start_loader_for(Some(CallbacksSnapshot::single(callbacks)?))
    }
    pub fn remove_callbacks(self: &Arc<Self>, callbacks: &Arc<dyn Callbacks>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.callbacks_monitor.enter();
        assert_ui_thread()?;
        let removed = self.change_callbacks(|current| {
            let index = current.iter().position(|entry| std::ptr::eq(
                Arc::as_ptr(entry).cast::<()>(), Arc::as_ptr(callbacks).cast::<()>()))?;
            let mut next = current.to_vec();
            next.remove(index);
            Some(next)
        })?;
        if removed && self.stop_loader() { self.start_loader()?; }
        Ok(())
    }
    fn change_callbacks(&self, change: impl Fn(&[Arc<dyn Callbacks>])
        -> Option<Vec<Arc<dyn Callbacks>>>) -> Result<bool, CallbackFailure> {
        // The array owns each callback directly; the old array releases after
        // the store, outside the lock.
        let retired = {
            let mut current = lock(&self.callbacks);
            let Some(next) = change(&current) else { return Ok(false); };
            std::mem::replace(&mut *current, Arc::new(next))
        };
        drop(retired);
        Ok(true)
    }
    pub fn force_reload(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        {
            let _monitor = self.monitor.enter();
            self.stop_loader();
            lock(&self.loader).model_loaded = false;
        }
        if self.has_callbacks() { self.start_loader()?; }
        Ok(())
    }
    pub fn rebind_callbacks(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if self.has_callbacks() { self.start_loader()?; }
        Ok(())
    }
    pub fn on_workspace_ui_changed(&self) -> Result<(), CallbackFailure> {
        let application = self.context.rooted()?;
        let app = self.app.upgrade().ok_or_else(|| CallbackFailure::new(UnpairedAppStateBackedge))?;
        let delegate = self.delegate.clone();
        let source = application.shared_application_reference();
        let original_fields = delegate.original_source(source.clone())?;
        app.executors()?.model.execute(crate::util::looper_executor::Runnable::new(move || {
            let _original_fields = &original_fields;
            delegate.workspace_load_complete()
        }), &source)
    }
    pub fn destroy(&self) -> Result<(), CallbackFailure> {
        // Original assignment is not under mLock, and precedes posting destroy.
        lock(&self.loader).model_destroyed = true;
        let application = self.context.rooted()?;
        let app = self.app.upgrade().ok_or_else(|| CallbackFailure::new(UnpairedAppStateBackedge))?;
        let delegate = self.delegate.clone();
        let source = application.shared_application_reference();
        let original_fields = delegate.original_source(source.clone())?;
        app.executors()?.model.execute(crate::util::looper_executor::Runnable::new(move || {
            let _original_fields = &original_fields;
            delegate.destroy()
        }), &source)
    }
    pub fn start_loader(self: &Arc<Self>) -> Result<bool, CallbackFailure> {
        self.start_loader_for(None)
    }
    fn start_loader_for(self: &Arc<Self>, new_callbacks: Option<Arc<CallbacksSnapshot>>)
        -> Result<bool, CallbackFailure> {
        let application = self.context.rooted()?;
        let app = self.app.upgrade().ok_or_else(|| CallbackFailure::new(UnpairedAppStateBackedge))?;
        // This original singleton call precedes mLock, even if there are no callbacks.
        app.item_install_queue()?.pause_model_push(2);
        let _monitor = self.monitor.enter();
        let was_running = self.stop_loader();
        let bind_directly = {
            let loader = lock(&self.loader);
            loader.model_loaded && !loader.is_loader_task_running
        };
        let bind_all = was_running || !bind_directly || new_callbacks.is_none();
        let callbacks = if bind_all { self.get_callbacks()? }
            else { new_callbacks.expect("original nonempty newCallbacks branch") };
        if callbacks.is_empty() { return Ok(false); }
        let executors = app.executors()?;
        for callback in callbacks.iter() {
            let source = callback.activity_source()?;
            let callback = callback.clone();
            executors.main.execute(crate::util::looper_executor::Runnable::new(move || callback.clear_pending_binds()), &source)?;
        }
        let binder = LauncherBinder::new(app.clone(), self.bg_data_model.clone(),
            self.bg_all_apps.clone(), callbacks.clone())?;
        if bind_directly {
            binder.bind_workspace(bind_all, true)?;
            binder.bind_all_apps()?;
            binder.bind_deep_shortcuts()?;
            binder.bind_widgets()?;
            if crate::config::feature_flags::FeatureFlags::change_model_delegate_loading_order(&self.context)? {
                self.delegate.bind_all_model_extras(&callbacks)?;
            }
            return Ok(true);
        }
        self.stop_loader();
        let task = LoaderTask::new(app, self.bg_all_apps.clone(), self.bg_data_model.clone(),
            self.delegate.clone(), binder)?;
        let retired = lock(&self.loader).task.replace(task.clone());
        drop(retired);
        // Original post, never execute-inline, even on the MODEL queue itself.
        // The actual Application source encloses task and release-return.
        let source = application.shared_application_reference();
        executors.model.post(crate::util::looper_executor::Runnable::new(move || task.run()), &source)?;
        Ok(false)
    }
    fn stop_loader(&self) -> bool {
        let _monitor = self.monitor.enter();
        let old_task = lock(&self.loader).task.take();
        if let Some(task) = old_task { task.stop_locked(); true } else { false }
    }
    pub(crate) fn begin_loader(self:&Arc<Self>,task:&Arc<LoaderTask>)
        -> Result<LoaderTransaction,CallbackFailure> {
        let _monitor=self.monitor.enter();
        let same=lock(&self.loader).task.as_ref().map_or(false,|current|Arc::ptr_eq(current,task));
        if !same {
            return Err(native_throwable_sdk::cancellation_exception_message(
                Some(&"Loader already stopped".to_utf16_vec())));
        }
        let mut loader=lock(&self.loader);
        loader.is_loader_task_running=true;
        loader.model_loaded=false;
        Ok(LoaderTransaction{model:self.clone(),task:task.clone(),closed:false})
    }
}
/// Original try-with-resources transaction; commit publishes loaded under mLock,
/// while every failure/cancellation still executes the same close prefix.
pub(crate) struct LoaderTransaction {
    model:Arc<LauncherModel>,task:Arc<LoaderTask>,closed:bool,
}
impl LoaderTransaction {
    pub fn commit(&self){
        let _monitor=self.model.monitor.enter();
        lock(&self.model.loader).model_loaded=true;
    }
    pub fn close(&mut self){
        if self.closed{return;}
        let _monitor=self.model.monitor.enter();
        let retired={
            let mut loader=lock(&self.model.loader);
            let retired=if loader.task.as_ref().map_or(false,|task|Arc::ptr_eq(task,&self.task)) {
                loader.task.take()
            } else {None};
            loader.is_loader_task_running=false;
            retired
        };
        self.closed=true;
        // Do not run APP task destruction under the native state borrow.
        drop(retired);
    }
}
impl Drop for LoaderTransaction {fn drop(&mut self){self.close();}}
impl crate::pm::install_session_tracker::Callback for LauncherModel {
    fn on_session_failure(&self, _package: &[u16], _user: i32) -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(UnpairedNewSessionModelTask))
    }
    fn on_update_session_display(&self, _package: &[u16], _user: i32,
        _info: &native_context_sdk::SessionInfo) -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(UnpairedNewSessionModelTask))
    }
    fn on_package_state_changed(&self, _state: i32, _package: &[u16], _user: i32, _progress: i32)
        -> Result<(), CallbackFailure> { Err(CallbackFailure::new(UnpairedNewSessionModelTask)) }
    fn on_install_session_created(&self, _info: &native_context_sdk::SessionInfo)
        -> Result<(), CallbackFailure> { Err(CallbackFailure::new(UnpairedNewSessionModelTask)) }
}
#[derive(Debug)]
struct UnpairedNewSessionModelTask;
impl std::fmt::Display for UnpairedNewSessionModelTask {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("NativeBoundary: new install-session ModelUpdateTask is not paired by the current empty restored-session input")
    }
}
impl std::error::Error for UnpairedNewSessionModelTask {}
fn assert_ui_thread() -> Result<(), CallbackFailure> {
    if crate::config::feature_flags::IS_STUDIO_BUILD &&
        !native_handler_runtime::Looper::main_queue().map_or(false,|queue| queue.is_current_thread()) {
        return Err(native_throwable_sdk::illegal_state_message(None));
    }
    Ok(())
}
#[derive(Debug)]
struct UnpairedAppStateBackedge;
impl std::fmt::Display for UnpairedAppStateBackedge {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("active LauncherModel source did not retain its same LauncherAppState")
    }
}
impl std::error::Error for UnpairedAppStateBackedge {}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
