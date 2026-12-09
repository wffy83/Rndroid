// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InsetsAnimationThread.java
// Copyright (C) 2020 The Android Open Source Project

//! Original InsetsAnimationThread class fields and ensure/release sequence.
//! This is AOSP's existing InsetsAnimations HandlerThread, not another worker,
//! queue implementation, callback registry or background-thread substitute.
use native_handler_runtime::{CallbackFailure, Handler, LooperError};
use crate::native_handler_runtime::HandlerThread;
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex};

static CLASS_MONITOR: ReentrantMutex<()> = ReentrantMutex::new(());
static FIELDS: Mutex<Fields> = Mutex::new(Fields { instance: None, handler: None });
struct Fields { instance: Option<Arc<InsetsAnimationThread>>, handler: Option<Handler> }

/// One original HandlerThread subclass allocation. Its native Thread body,
/// blocking getLooper and Android Thread identity remain in the Runtime owner.
pub struct InsetsAnimationThread { thread: HandlerThread }
fn failure_from_io(error: std::io::Error) -> CallbackFailure {
    // HandlerThread's construct/start IO wrapper already carries the original
    // owned Throwable/CallbackFailure. Do not erase it into an IO diagnostic.
    error.get_ref().and_then(|error| error.downcast_ref::<CallbackFailure>()).cloned()
        .unwrap_or_else(|| CallbackFailure::new(error))
}
fn ensure_thread_locked() -> Result<(), CallbackFailure> {
    if FIELDS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).instance.is_none() {
        let thread = HandlerThread::construct("InsetsAnimations", 0).map_err(failure_from_io)?;
        let instance = Arc::new(InsetsAnimationThread { thread });
        let retired = std::mem::replace(&mut FIELDS.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).instance, Some(instance.clone()));
        drop(retired);
        // Original assignment precedes start. Start/getLooper/Handler failure
        // leaves that exact sInstance published and sHandler unchanged.
        instance.thread.start_constructed().map_err(failure_from_io)?;
        let queue = instance.thread.looper_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        queue.set_trace_tag(1 << 3);
        // Original evaluates getLooper a second time for new Handler(looper).
        let queue = instance.thread.looper_queue();
        let handler = Handler::new_on_queue(queue.as_ref())?;
        let retired = std::mem::replace(&mut FIELDS.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).handler, Some(handler));
        drop(retired);
    }
    Ok(())
}
/// Original synchronized get, including partially initialized start failures.
pub fn get() -> Result<Arc<InsetsAnimationThread>, CallbackFailure> {
    let _monitor = CLASS_MONITOR.lock();
    ensure_thread_locked()?;
    Ok(FIELDS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).instance.clone()
        .expect("ensureThreadLocked normal constructor assigns original instance"))
}
/// Original synchronized getHandler. A prior failed start can leave sHandler
/// null; callers preserve their own original nullable receiver dereference.
pub fn get_handler() -> Result<Option<Handler>, CallbackFailure> {
    let _monitor = CLASS_MONITOR.lock();
    ensure_thread_locked()?;
    Ok(FIELDS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).handler.clone())
}
/// Original safe quit then field clearing. It does not join or block waiting
/// for termination; due messages and their original roots follow quitSafely.
pub fn release() -> Result<(), CallbackFailure> {
    let _monitor = CLASS_MONITOR.lock();
    let instance = FIELDS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).instance.clone();
    let Some(instance) = instance else { return Ok(()); };
    let queue = instance.thread.looper_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    queue.quit(true).map_err(|error| match error {
        LooperError::CallbackFailed(failure) => failure,
        error => CallbackFailure::new(error),
    })?;
    let retired = FIELDS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).instance.take();
    drop(retired);
    let retired = FIELDS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).handler.take();
    drop(retired);
    Ok(())
}
