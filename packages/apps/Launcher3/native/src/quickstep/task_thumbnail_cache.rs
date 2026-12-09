// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TaskThumbnailCache, high-resolution policy and worker/MAIN publication.
//! No task/snapshot fetch or preload is initiated by this constructor.
use super::{recents_executor::RecentsExecutor,views::recents_view::model_callbacks::RecentsCallbacks,util::task_key_lru_cache::TaskKeyLruCache};
use native_systemui_shared::listener_list::{ListenerError, ListenerList, Traversal};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc,atomic::{AtomicBool,Ordering}};
pub struct HighResLoadingState{
    callbacks:ListenerList<RecentsCallbacks>,force_high_res:bool,visible:AtomicBool,flinging_fast:AtomicBool,enabled:AtomicBool,
}
impl HighResLoadingState{
    fn new()->Result<Arc<Self>,CallbackFailure>{
        // Original mCallbacks initializer precedes supportsLowResThumbnails.
        let callbacks = ListenerList::default();
        let resources=native_system_resources_client::Resources::system();
        let id=resources.named_identifier("config_lowResTaskSnapshotScale","dimen","android")
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let supports=if id!=0{0.0<resources.float(id)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?}else{true};
        Ok(Arc::new(Self{callbacks,force_high_res:!supports,visible:AtomicBool::new(false),
            flinging_fast:AtomicBool::new(false),enabled:AtomicBool::new(false)}))
    }
    pub fn add_callback(&self, callback: Option<&Arc<RecentsCallbacks>>) -> Result<(), CallbackFailure> {
        self.callbacks.add(callback.map(|callback| (callback.original_identity() as u64, callback.clone())))
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())
    }

    pub fn remove_callback(&self, callback: Option<&Arc<RecentsCallbacks>>) {
        self.callbacks.remove(callback.map(|callback| callback.original_identity() as u64));
    }

    pub fn is_enabled(&self) -> bool { self.enabled.load(Ordering::Relaxed) }
    pub fn is_visible(&self) -> bool { self.visible.load(Ordering::Relaxed) }

    pub fn set_visible(&self, visible: bool) -> Result<(), CallbackFailure> {
        self.visible.store(visible, Ordering::Relaxed);
        self.update_state()
    }

    pub fn set_flinging_fast(&self, fast: bool) -> Result<(), CallbackFailure> {
        self.flinging_fast.store(fast, Ordering::Relaxed);
        self.update_state()
    }

    fn update_state(&self) -> Result<(), CallbackFailure> {
        let previous = self.enabled.load(Ordering::Relaxed);
        let enabled = self.force_high_res || (self.visible.load(Ordering::Relaxed)
            && !self.flinging_fast.load(Ordering::Relaxed));
        self.enabled.store(enabled, Ordering::Relaxed);
        if previous != enabled {
            self.callbacks.visit(Traversal::Reverse, ListenerError::into_callback_failure, |callback| {
                callback.high_res_loading_changed(self.enabled.load(Ordering::Relaxed))
            })?;
        }
        Ok(())
    }
}
use crate::{
    quickstep::util::task_key_lru_cache::{CacheKey, TaskLoad},
    util::looper_executor::{LooperExecutor, Runnable},
};
use native_systemui_shared::thumbnail_data::{self, ThumbnailData};

type ThumbnailCallback = Arc<dyn Fn(Arc<ThumbnailData>) -> Result<(), CallbackFailure> + Send + Sync>;

pub struct ThumbnailRequest {
    task: Arc<TaskLoad>,
    cancelled: Arc<AtomicBool>,
}

impl ThumbnailRequest {
    pub fn cancel(&self) { self.cancelled.store(true, Ordering::Release); }

    pub fn is_pending(&self) -> bool {
        self.task.is_current() && !self.cancelled.load(Ordering::Acquire)
    }
}

pub struct TaskThumbnailCache {
    executor: Arc<RecentsExecutor>,
    main: LooperExecutor,
    context: InwardApplicationContext,
    high_res: Arc<HighResLoadingState>,
    cache_size: i32,
    enable_preloading: bool,
    cache: TaskKeyLruCache<ThumbnailData>,
}
impl TaskThumbnailCache{
    pub fn new(context:&InwardApplicationContext,executor:Arc<RecentsExecutor>)->Result<Arc<Self>,CallbackFailure>{
        let high_res=HighResLoadingState::new()?;
        let application=context.rooted()?;let resources=Context::from(&application).context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let cache_size=resources.integer(crate::r::RECENTS_THUMBNAIL_CACHE_SIZE)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let enable_preloading=resources.boolean(crate::r::CONFIG_ENABLE_TASK_SNAPSHOT_PRELOADING)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let cache=TaskKeyLruCache::new(cache_size);
        let main = crate::image::class_fields()?.executors(context)?.main.clone();
        Ok(Arc::new(Self { executor, main, context: context.clone(),
            high_res, cache_size, enable_preloading, cache }))
    }
    pub fn high_res_loading_state(&self)->Arc<HighResLoadingState>{self.high_res.clone()}
    pub fn cache_size(&self)->i32{self.cache_size}
    pub fn is_preloading_enabled(&self)->bool{self.enable_preloading&&self.high_res.is_visible()}
    pub fn clear(&self)->Result<(),CallbackFailure>{self.cache.evict_all(); Ok(())}
    pub fn remove_task_id(&self,id:i32)->Result<(),CallbackFailure>{self.cache.remove_task_id(id); Ok(())}
    pub fn remove(&self,key:&native_systemui_shared::task::TaskKey)->Result<(),CallbackFailure>{self.cache.remove_task_id(key.id); Ok(())}
    pub fn update_task_snapshot(&self, id: i32, thumbnail: &Arc<ThumbnailData>) -> Result<(), CallbackFailure> {
        crate::util::preconditions::assert_ui_thread()?;
        self.cache.update_if_already_in_cache(id, thumbnail.clone());
        Ok(())
    }

    /// updateThumbnailInCache uses a low-resolution request, on the same
    /// executor and with the same cache validity rules as a visible request.
    pub fn preload(self: &Arc<Self>, key: CacheKey) -> Result<(), CallbackFailure> {
        self.load(key, true, Arc::new(|_| Ok(())))?;
        Ok(())
    }

    /// Original cache hit delivery is synchronous on MAIN. A miss runs the same Recents worker,
    /// then posts one result on MAIN. Cancelling before publication prevents the old put/callback.
    pub fn load(self: &Arc<Self>, key: CacheKey, low_resolution: bool, apply: ThumbnailCallback)
        -> Result<Option<ThumbnailRequest>, CallbackFailure> {
        crate::util::preconditions::assert_ui_thread()?;
        let task = self.cache.begin_load(key, None);
        if let Some(value) = self.cache.get_for_load(&task) {
            if value.matches_resolution(low_resolution) {
                apply(value)?;
                return Ok(None);
            }
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        let request = ThumbnailRequest { task: task.clone(), cancelled: cancelled.clone() };
        let cache = self.clone();
        let source = self.context.rooted()?.shared_application_reference();
        self.executor.execute(Box::new(move || {
            if !task.is_current() || cancelled.load(Ordering::Acquire) { return Ok(()); }
            let thumbnail = thumbnail_data::load(key.id, low_resolution);
            if !task.is_current() || cancelled.load(Ordering::Acquire) { return Ok(()); }
            let thumbnail = Arc::new(thumbnail?);
            let task = task.clone();
            let cancelled = cancelled.clone();
            let cache = cache.clone();
            let apply = apply.clone();
            let main = cache.main.clone();
            main.execute(Runnable::new(move || {
                if !task.is_current() || cancelled.load(Ordering::Acquire) { return Ok(()); }
                if !thumbnail.matches_resolution(false) {
                    if let Some(current) = cache.cache.get_for_load(&task) {
                        if current.matches_resolution(false) {
                            return apply(current);
                        }
                    }
                }
                if cache.cache.put_from_load(&task, thumbnail.clone())? {
                    apply(thumbnail.clone())?;
                }
                Ok(())
            }), &source)
        }))?;
        Ok(Some(request))
    }
}
