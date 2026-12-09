// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WallpaperLocalColorExtractor on its injected original LongExecutor. The
//! inward callback is weak; every accepted task carries the actual Engine and
//! enclosing Service/Wrapper source from BEFORE queue admission.
use super::canvas_engine::CanvasEngine;
use crate::concurrency::executor_impl::{ExecutorImpl, Runnable};
use native_bitmap_client::Bitmap;
use native_handler_runtime::CallbackFailure;
use native_application_abi::SharedReference;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use parking_lot::ReentrantMutex;

struct Fields {
    mini: Option<Bitmap>,
    display_width: i32,
    display_height: i32,
    pages: i32,
    bitmap_width: i32,
    bitmap_height: i32,
    // The selected Engine protocol has no nonempty local-region producer.
    // Keep the original collections and a reached unpaired sampling boundary,
    // rather than replace the callback with a successful empty-area stub.
    pending: Vec<SharedReference>,
    processed: Vec<SharedReference>,
}
pub(super) struct WallpaperLocalColorExtractor {
    monitor: ReentrantMutex<()>,
    fields: Mutex<Fields>,
    executor: Arc<ExecutorImpl>,
    callback: Weak<CanvasEngine>,
}
impl WallpaperLocalColorExtractor {
    pub(super) fn new(executor: Arc<ExecutorImpl>, callback: Weak<CanvasEngine>) -> Arc<Self> {
        Arc::new(Self { monitor: ReentrantMutex::new(()), fields: Mutex::new(Fields {
            mini: None, display_width: -1, display_height: -1, pages: -1,
            bitmap_width: -1, bitmap_height: -1, pending: Vec::new(), processed: Vec::new(),
        }), executor, callback })
    }
    fn post(self: &Arc<Self>, body: impl Fn(&Self, &Arc<CanvasEngine>)
        -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Result<(), CallbackFailure> {
        let callback = self.callback.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                "Native WallpaperLocalColorExtractor callback is retired")))?;
        let source = callback.work_source()?;
        let extractor = self.clone();
        self.executor.execute_with_source(Runnable::new(move || body(&extractor, &callback)), source.as_reference())
    }
    pub(super) fn set_display_dimensions(self: &Arc<Self>, width: i32, height: i32)
        -> Result<(), CallbackFailure> {
        self.post(move |this, callback| {
            let _monitor = this.monitor.lock();
            {
                let mut fields = lock(&this.fields);
                if fields.display_width == width && fields.display_height == height { return Ok(()); }
                fields.display_width = width;
                fields.display_height = height;
            }
            this.process_colors(callback)
        })
    }
    pub(super) fn on_bitmap_changed(self: &Arc<Self>, bitmap: Bitmap) -> Result<(), CallbackFailure> {
        self.post(move |this, callback| {
            let _monitor = this.monitor.lock();
            // Java re-evaluates each getter at the original statement, rather
            // than treating a prior dimension snapshot as the Bitmap state.
            if bitmap.width()? <= 0 || bitmap.height()? <= 0 {
                return log_error("Attempt to extract colors from an invalid bitmap");
            }
            lock(&this.fields).bitmap_width = bitmap.width()?;
            lock(&this.fields).bitmap_height = bitmap.height()?;
            trace_begin("WallpaperLocalColorExtractor#createMiniBitmap");
            let smallest = bitmap.width()?.min(bitmap.height()?);
            let scale = 1.0_f32.min(128.0_f32 / smallest as f32);
            let mini = bitmap.scaled((scale * bitmap.width()? as f32) as i32,
                (scale * bitmap.height()? as f32) as i32, false)?;
            trace_end();
            let retired = lock(&this.fields).mini.replace(mini);
            // Assignment, not an invented recycle: the original replaces
            // this Bitmap reference before its callback can reenter.
            drop(retired);
            callback.on_mini_bitmap_updated()?;
            this.recompute_colors(callback)
        })
    }
    pub(super) fn on_page_changed(self: &Arc<Self>, pages: i32) -> Result<(), CallbackFailure> {
        self.post(move |this, callback| {
            let _monitor = this.monitor.lock();
            let mini = {
                let mut fields = lock(&this.fields);
                if fields.pages == pages { return Ok(()); }
                fields.pages = pages;
                fields.mini.clone()
            };
            if let Some(mini) = mini {
                if !mini.is_recycled()? { this.recompute_colors(callback)?; }
            }
            Ok(())
        })
    }
    fn recompute_colors(&self, callback: &Arc<CanvasEngine>) -> Result<(), CallbackFailure> {
        {
            let mut fields = lock(&self.fields);
            let processed = std::mem::take(&mut fields.processed);
            fields.pending.extend(processed);
            // The moved entries are the SAME RectF objects, not new regions.
        }
        self.process_colors(callback)
    }
    fn process_colors(&self, callback: &Arc<CanvasEngine>) -> Result<(), CallbackFailure> {
        let mini = lock(&self.fields).mini.clone();
        let Some(mini) = mini else { return Ok(()); };
        if mini.is_recycled()? { return Ok(()); }
        {
            let fields = lock(&self.fields);
            if fields.display_width < 0 || fields.display_height < 0 || fields.pages < 0 { return Ok(()); }
        }
        trace_begin("WallpaperLocalColorExtractor#processColorsInternal");
        let regions = {
            let mut fields = lock(&self.fields);
            if !fields.pending.is_empty() {
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "Native WallpaperLocalColorExtractor nonempty RectF sampling is unpaired")));
            }
            let regions = fields.pending.clone();
            fields.pending.clear();
            regions
        };
        trace_end();
        // This callback is mandatory even for the real zero-iteration loop:
        // Engine still reads SYSTEM colors and updates its dimming state.
        callback.on_colors_processed(&regions, &[])
    }
    pub(super) fn clean_up(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.post(|this, _callback| {
            let _monitor = this.monitor.lock();
            let mini = lock(&this.fields).mini.clone();
            if let Some(mini) = mini {
                mini.recycle()?;
                let retired = lock(&this.fields).mini.take();
                drop(retired);
            }
            let retired = {
                let mut fields = lock(&this.fields);
                (std::mem::take(&mut fields.processed), std::mem::take(&mut fields.pending))
            };
            drop(retired);
            Ok(())
        })
    }
}
fn log_error(message: &str) -> Result<(), CallbackFailure> {
    native_log_output::error_nullable(native_log_output::MAIN,
        Some(&"WallpaperLocalColorExtractor".encode_utf16().collect::<Vec<_>>()),
        Some(&message.encode_utf16().collect::<Vec<_>>())).map(|_| ())
}
fn trace_begin(name: &str) { native_trace_client::trace_begin(1 << 12, Some(name)); }
fn trace_end() { native_trace_client::trace_end(1 << 12); }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
