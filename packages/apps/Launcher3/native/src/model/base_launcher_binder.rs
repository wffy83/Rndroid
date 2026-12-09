// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseLauncherBinder's all-at-once workspace binding path.
//! Model copies retain the same ItemInfo objects; each accepted MAIN task keeps
//! its actual callback Activity source until dispatch/recycle has returned.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{bg_data_model::{BgDataModel, Callbacks}, data::item_info_ref::ItemInfoRef,
    model_utils::{filter_current_workspace_items, sort_workspace_items_spatially}};
use crate::{launcher_app_state::LauncherAppState, launcher_model::CallbacksSnapshot,
    util::{looper_executor::{LooperExecutor, Runnable}, runnable_list::RunnableList}};
use native_handler_runtime::CallbackFailure;
use std::{rc::Rc, sync::{Arc,Weak,atomic::{AtomicI32,Ordering}}};

const ITEMS_CHUNK: usize = 6;
type CallbackTask = Arc<dyn Fn(&dyn Callbacks) -> Result<(), CallbackFailure> + Send + Sync>;

// The two original pending Runnables own their captures (the app state or
// the callbacks object) directly.
struct PendingTask { runnable: Runnable }
impl PendingTask {
    fn append_to(&self, tasks: &RunnableList) -> Result<(), CallbackFailure> {
        let runnable = self.runnable.clone();
        tasks.add(Some(Box::new(move || runnable.run())))
    }
}

pub struct BaseLauncherBinder {
    app: Weak<LauncherAppState>,
    context:native_application_client::InwardApplicationContext,
    data_model: Arc<BgDataModel>,
    callbacks: Arc<CallbacksSnapshot>,
    all_apps:Arc<std::sync::Mutex<super::all_apps_list::AllAppsList>>,
    ui_executor: LooperExecutor,
    my_binding_id:AtomicI32,
}

impl BaseLauncherBinder {
    pub fn new(app: Arc<LauncherAppState>, data_model: Arc<BgDataModel>,
        all_apps:Arc<std::sync::Mutex<super::all_apps_list::AllAppsList>>,
        callbacks: Arc<CallbacksSnapshot>, ui_executor: LooperExecutor) -> Self {
        Self { context:app.application_context().clone(), app:Arc::downgrade(&app),
            data_model, callbacks, all_apps, ui_executor, my_binding_id:AtomicI32::new(0) }
    }
    pub fn callbacks(&self)->&Arc<CallbacksSnapshot>{&self.callbacks}
    pub fn bind_widgets(self:&Arc<Self>)->Result<(),CallbackFailure>{
        let widgets=self.data_model.widgets_model().get_widgets_list_for_picker(&self.context)?;
        self.execute_callbacks_task(Arc::new(move|callbacks|callbacks.bind_all_widgets(&widgets)))
    }
    pub fn bind_deep_shortcuts(self:&Arc<Self>)->Result<(),CallbackFailure>{
        let shortcuts={let _monitor=self.data_model.monitor.enter();
            self.data_model.deep_shortcut_map.snapshot()?};
        self.execute_callbacks_task(Arc::new(move|callbacks|callbacks.bind_deep_shortcut_map(&shortcuts)))
    }
    pub fn bind_workspace(&self,increment_bind_id:bool,is_bind_sync:bool)->Result<(),CallbackFailure>{
        if crate::config::feature_flags::FeatureFlags::enable_workspace_loading_optimization(&self.context)?{
            return Err(CallbackFailure::new(UnpairedOptimizedBinder));
        }
        self.bind_workspace_all_at_once(increment_bind_id,is_bind_sync)
    }
    pub fn bind_all_apps(self:&Arc<Self>)->Result<(),CallbackFailure>{
        let apps:super::bg_data_model::AppInfoArray=super::all_apps_list::AllAppsList::copy_data(&self.all_apps)?.into();
        let flags=self.all_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags();
        let packages=super::bg_data_model::collect_app_uids(&apps)?;
        self.execute_callbacks_task(Arc::new(move|callbacks|callbacks.bind_all_applications(&apps,flags,&packages)))
    }
    pub(crate) fn execute_callbacks_task(self:&Arc<Self>,task:CallbackTask)->Result<(),CallbackFailure>{
        let application=self.context.rooted()?;
        let source=application.shared_application_reference();
        let this=self.clone();
        self.ui_executor.execute(Runnable::new(move||{
            if this.my_binding_id.load(Ordering::SeqCst)!=this.data_model.last_bind_id(){
                native_log_output::debug_nullable(native_log_output::MAIN,
                    Some(&"LauncherBinder".to_utf16_vec()),
                    Some(&"Too many consecutive reloads, skipping obsolete data-bind".to_utf16_vec()))?;
                return Ok(());
            }
            for callbacks in this.callbacks.iter(){
                task(callbacks.as_ref())?;
            }
            Ok(())
        }),&source)
    }
    pub fn new_idle_lock(&self,task:Arc<super::loader_task::LoaderTask>)
        ->Result<Arc<crate::util::looper_idle_lock::LooperIdleLock>,CallbackFailure>{
        let application=self.context.rooted()?;
        let queue=self.ui_executor.queue();
        let idle=crate::util::looper_idle_lock::LooperIdleLock::new(task,queue.clone(),&application.application_reference())?;
        if queue.is_idle(){native_handler_runtime::IdleHandler::queue_idle(idle.as_ref())?;}
        Ok(idle)
    }

    /// Original non-optimized branch of bindWorkspace. The actual FeatureFlags
    /// caller selects this method; it does not force or cache a flag value here.
    pub fn bind_workspace_all_at_once(&self, increment_bind_id: bool, is_bind_sync: bool)
        -> Result<(), CallbackFailure> {
        let application=self.context.rooted()?;
        let app=self.app.upgrade().ok_or_else(||CallbackFailure::new(UnpairedBinderApp))?;
        let snapshot = self.data_model.workspace_snapshot(increment_bind_id,
            crate::config::feature_flags::QSB_ON_FIRST_SCREEN);
        self.my_binding_id.store(snapshot.binding_id,Ordering::SeqCst);
        for callbacks in self.callbacks.iter() {
            let current_screens = callbacks.get_pages_to_bind_synchronously(
                &snapshot.ordered_screen_ids)?.ok_or_else(||
                    CallbackFailure::new(UnpairedNullCallbackPages))?;
            let mut workspace_items = snapshot.workspace_items.clone();
            let mut widgets = snapshot.app_widgets.clone();
            let (mut current_items, mut other_items) =
                filter_current_workspace_items(&current_screens, &mut workspace_items);
            let (current_widgets, other_widgets) =
                filter_current_workspace_items(&current_screens, &mut widgets);
            let profile = app.invariant_device_profile().fields();
            sort_workspace_items_spatially(&mut current_items, profile.num_rows,
                profile.num_columns, crate::config::feature_flags::IS_STUDIO_BUILD)?;
            sort_workspace_items_spatially(&mut other_items, profile.num_rows,
                profile.num_columns, crate::config::feature_flags::IS_STUDIO_BUILD)?;

            self.execute(callbacks, snapshot.binding_id, Arc::new(|callbacks| {
                callbacks.clear_pending_binds()?;
                callbacks.start_binding()
            }))?;
            let screens = snapshot.ordered_screen_ids.clone();
            self.execute(callbacks, snapshot.binding_id,
                Arc::new(move |callbacks| callbacks.bind_screens(&screens)))?;
            self.bind_items(callbacks, snapshot.binding_id, &current_items, false, None)?;
            self.bind_items(callbacks, snapshot.binding_id, &current_widgets, true, None)?;
            if !crate::config::feature_flags::FeatureFlags::change_model_delegate_loading_order(&self.context)? {
                for item in &snapshot.extra_items {
                    let item = item.clone();
                    self.execute(callbacks, snapshot.binding_id,
                        Arc::new(move |callbacks| callbacks.bind_extra_container_items(&item)))?;
                }
            }

            // Original pendingExecutor is RunnableList.add, not another queue.
            // Only its Send task contents travel from MODEL. The actual original
            // main-only RunnableList is created on MAIN before the UI receives it.
            let mut pending = Vec::new();
            self.bind_items(callbacks, snapshot.binding_id, &other_items, false,
                Some(&mut pending))?;
            self.bind_items(callbacks, snapshot.binding_id, &other_widgets, true,
                Some(&mut pending))?;
            let pages = current_screens.clone();
            pending.push(self.callback_runnable(callbacks, snapshot.binding_id,
                Arc::new(move |callbacks| callbacks.finish_binding_items(&pages)))?);
            let app = app.clone();
            // This action is NOT an obsolete-binding guarded callback task in
            // the original. It follows finishBindingItems in the same list.
            pending.push(PendingTask { runnable: Runnable::new(move || {
                app.executors()?.model.set_thread_priority(0)?;
                app.item_install_queue()?.resume_model_push(2)
            }) });

            let app = self.app.upgrade().ok_or_else(||CallbackFailure::new(UnpairedBinderApp))?;
            let pages = current_screens;
            let item_count = snapshot.item_count;
            self.execute(callbacks, snapshot.binding_id, Arc::new(move |callbacks| {
                app.executors()?.model.set_thread_priority(10)?;
                let pending_tasks: Rc<RunnableList> = Rc::new(RunnableList::default());
                for task in &pending {
                    task.append_to(&pending_tasks)?;
                }
                callbacks.on_initial_bind_complete(pages.clone(), pending_tasks,
                    item_count, is_bind_sync)
            }))?;
            // Original UnifiedWorkspaceBinder calls this directly on MODEL,
            // after posting onInitialBindComplete; it is not another MAIN post.
            callbacks.bind_string_cache(self.data_model.string_cache())?;
        }
        drop(app);drop(application);
        Ok(())
    }

    fn execute(&self, callbacks: &Arc<dyn Callbacks>, binding_id: i32,
        task: CallbackTask) -> Result<(), CallbackFailure> {
        let source = callbacks.activity_source()?;
        self.ui_executor.execute(self.callback_runnable_with_source(callbacks,
            binding_id, task, source.clone()), &source)
    }

    fn callback_runnable(&self, callbacks: &Arc<dyn Callbacks>, binding_id: i32,
        task: CallbackTask) -> Result<PendingTask, CallbackFailure> {
        // The pending list outlives the loader's CallbacksSnapshot. Its proxy
        // contains only an inward Activity binding, so carry the actual root.
        let source = callbacks.activity_source()?;
        Ok(PendingTask { runnable: self.callback_runnable_with_source(
            callbacks, binding_id, task, source) })
    }

    fn callback_runnable_with_source(&self, callbacks: &Arc<dyn Callbacks>, binding_id: i32,
        task: CallbackTask, source: native_application_abi::SharedReference) -> Runnable {
        // Ordinary tuple ownership also fixes retirement order: callbacks and
        // task captures finish releasing before their Activity root.
        let captured = (callbacks.clone(), self.data_model.clone(), task, source);
        Runnable::new(move || {
            let (callbacks, data_model, task, _source) = &captured;
            Self::run_callback_task(callbacks.as_ref(), data_model, binding_id, task)
        })
    }

    fn run_callback_task(callbacks: &dyn Callbacks, data_model: &BgDataModel,
        binding_id: i32, task: &CallbackTask) -> Result<(), CallbackFailure> {
        if binding_id != data_model.last_bind_id() {
            native_log_output::debug(native_log_output::MAIN, "LauncherBinder",
                "Too many consecutive reloads, skipping obsolete data-bind");
            return Ok(());
        }
        task(callbacks)
    }

    fn bind_items(&self, callbacks: &Arc<dyn Callbacks>, binding_id: i32,
        items: &[ItemInfoRef], widgets: bool, mut pending: Option<&mut Vec<PendingTask>>)
        -> Result<(), CallbackFailure> {
        let chunk = if widgets { 1 } else { ITEMS_CHUNK };
        for items in items.chunks(chunk) {
            let items = items.to_vec();
            let task: CallbackTask = Arc::new(move |callbacks| callbacks.bind_items(&items, false));
            if let Some(pending) = pending.as_deref_mut() {
                pending.push(self.callback_runnable(callbacks, binding_id, task)?);
            } else { self.execute(callbacks, binding_id, task)?; }
        }
        Ok(())
    }
}

#[derive(Debug)]struct UnpairedBinderApp;
impl std::fmt::Display for UnpairedBinderApp{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("Unpaired: original LauncherBinder escaped its Application source")
    }
}
impl std::error::Error for UnpairedBinderApp{}
#[derive(Debug)]struct UnpairedOptimizedBinder;
impl std::fmt::Display for UnpairedOptimizedBinder{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("Unpaired: enabled original DisjointWorkspaceBinder")
    }
}
impl std::error::Error for UnpairedOptimizedBinder{}

// The selected Launcher implementation always constructs and returns IntSet.
// Other, unselected Callbacks returning null still need the original object's
// toString for Objects.requireNonNull's message; do not invent its identity.
#[derive(Debug)]
struct UnpairedNullCallbackPages;
impl std::fmt::Display for UnpairedNullCallbackPages {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Unpaired: null Callback screen ids require original object toString")
    }
}
impl std::error::Error for UnpairedNullCallbackPages {}
