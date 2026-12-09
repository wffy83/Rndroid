// Copyright (C) 2015 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The actual ImageWallpaper Service subclass. Its main lifecycle and worker
//! virtuals share this allocation, not a second Service or main-thread Rc view.
use crate::{concurrency::executor_impl::ExecutorImpl, settings::user_tracker::UserTracker};
use native_handler_runtime::{callback_failure_from_io, CallbackFailure, HandlerThread, MessageQueue};
use native_wallpaper_service_sdk::{EngineSubclassReference, ServiceVirtualReference, WallpaperService, WallpaperServiceCallbacks};
use std::sync::{Arc, Mutex, MutexGuard};

use super::canvas_engine::CanvasEngine;

/// Original final injection fields, volatile page state and nullable mWorker.
/// No field strongly references the issuing Application/ServiceRecord.
pub struct ImageWallpaper {
    superclass: WallpaperService,
    pub(super) long_executor: Arc<ExecutorImpl>,
    pub(super) user_tracker: Arc<dyn UserTracker>,
    worker: Mutex<Option<Arc<HandlerThread>>>,
    pages: Mutex<(i32, bool)>,
}
impl ImageWallpaper {
    /// Original super() precedes assignments of the supplied real providers.
    pub fn new(long_executor: Arc<ExecutorImpl>, user_tracker: Arc<dyn UserTracker>)
        -> Result<Arc<Self>, CallbackFailure> {
        let superclass = WallpaperService::new()?;
        Ok(Arc::new(Self { superclass, long_executor, user_tracker,
            worker: Mutex::new(None), pages: Mutex::new((1, false)) }))
    }
    pub fn superclass(&self) -> &WallpaperService { &self.superclass }

    /// Original inherited Object identity on this complete Service allocation,
    /// not its lifecycle envelope, weak worker binding or superclass peer.
    pub(crate) fn identity_hash_code(&self) -> i32 { self as *const Self as usize as i32 }
    /// Main lifecycle: original super.onCreate, then mWorker assignment, then
    /// start. A start failure preserves the already committed worker field.
    pub fn on_create(&self) -> Result<(), CallbackFailure> {
        self.superclass.on_create()?;
        let worker = Arc::new(HandlerThread::construct("ImageWallpaper", 0)
            .map_err(callback_failure_from_io)?);
        let retired = lock(&self.worker).replace(worker.clone());
        drop(retired);
        worker.start_constructed().map_err(callback_failure_from_io)
    }
    /// There is no ImageWallpaper onDestroy override. Do not invent a worker
    /// shutdown or change the superclass's actual engine destruction order.
    pub fn on_destroy(&self) -> Result<(), CallbackFailure> { self.superclass.on_destroy() }
    /// Final superclass onBind returns a NEW original wrapper for every bind.
    pub fn on_bind(&self) -> Result<binder::SpIBinder, CallbackFailure> {
        self.superclass.on_bind()
    }
    pub(super) fn computed_pages(&self) -> Option<i32> {
        let state = lock(&self.pages);
        state.1.then_some(state.0)
    }
    pub(super) fn update_pages(&self, pages: i32) -> bool {
        let mut state = lock(&self.pages);
        if state.0 == pages && state.1 { return false; }
        *state = (pages, true);
        true
    }

    /// Inward worker virtual facet only. Frame already roots the same complete
    /// ServiceRecord/image BEFORE dispatch; the binding never pins this Service.
    pub fn virtual_reference(self: &Arc<Self>) -> ServiceVirtualReference {
        ServiceVirtualReference::for_service(self)
    }
}

impl WallpaperServiceCallbacks for ImageWallpaper {
    fn provide_engine_looper(&self) -> Result<Option<MessageQueue>, CallbackFailure> {
        match lock(&self.worker).clone() {
            Some(worker) => Ok(worker.looper_queue()),
            None => self.superclass.provide_engine_looper().map(Some),
        }
    }

    fn create_engine(self: &Arc<Self>) -> Result<Option<EngineSubclassReference>, CallbackFailure> {
        Ok(Some(EngineSubclassReference::for_engine(CanvasEngine::new(self)?)))
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
