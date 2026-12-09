// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/QueuedWork.java
// Copyright (C) 2010 The Android Open Source Project

//! android.app.QueuedWork: one process-wide work/finisher queue and original lazy HandlerThread.
#![allow(missing_docs)]
use native_handler_runtime::{CallbackFailure, MessageOptions, TypedEventDispatcher, TypedHandler};
use crate::native_handler_runtime::HandlerThread;
use parking_lot::{Mutex, ReentrantMutex};
use crate::native_strictmode_runtime::NativeStrictMode;
use std::{collections::VecDeque, ffi::CString, sync::Arc, time::{SystemTime, UNIX_EPOCH}};


/// Identity retained by the work and finisher lists.
#[derive(Clone)]
pub(crate) struct Work(Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>);

impl Work {
    pub(crate) fn new<F: Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static>(callback: F) -> Self {
        Self(Arc::new(callback))
    }

    fn run(&self) -> Result<(), CallbackFailure> {
        (self.0)()
    }
}

struct State {
    handler: Option<TypedHandler<Run>>,
    thread: Option<HandlerThread>,
    work: VecDeque<Work>,
    finishers: VecDeque<Work>,
    can_delay: bool,
    waits: i32,
    histogram: [i32; 16],
}
static STATE: Mutex<State> = Mutex::new(State { handler: None, thread: None,
    work: VecDeque::new(), finishers: VecDeque::new(), can_delay: true, waits: 0, histogram: [0; 16] });
static PROCESSING: ReentrantMutex<()> = ReentrantMutex::new(());
struct Run;
struct Dispatcher;
impl TypedEventDispatcher<Run> for Dispatcher {
    fn dispatch(&self, _: Run) { unreachable!("QueuedWork uses fallible dispatch") }
    fn try_dispatch(&self, _: Run) -> Result<(), CallbackFailure> { process_pending() }
}
fn handler(state: &mut State) -> Result<TypedHandler<Run>, CallbackFailure> {
    if state.handler.is_none() {
        let thread = HandlerThread::start("queued-work-looper", -2).map_err(CallbackFailure::new)?;
        let handler = thread.create_handler(false, false).typed(Arc::new(Dispatcher));
        state.thread = Some(thread);
        state.handler = Some(handler);
    }
    Ok(state.handler.as_ref().unwrap().clone())
}
fn process_pending() -> Result<(), CallbackFailure> {
    let _processing = PROCESSING.lock(); // Java monitor is reentrant and spans the entire batch.
    let work = {
        let mut state = STATE.lock();
        let work = std::mem::take(&mut state.work);
        handler(&mut state)?.handler().remove_messages(1);
        work
    };
    for work in work { work.run()?; }
    Ok(())
}
/// Work currently enqueued on the original process-wide handler.
pub(crate) fn has_pending_work() -> bool {
    !STATE.lock().work.is_empty()
}

/// Queues work and preserves the original closed-queue behavior.
pub(crate) fn queue(work: Work, should_delay: bool) -> Result<(), CallbackFailure> {
    let handler = handler(&mut STATE.lock())?;
    let mut state = STATE.lock();
    state.work.push_back(work);
    let delay = if should_delay && state.can_delay { 100 } else { 0 };
    match handler.send_delayed(Run, delay, MessageOptions { what: 1, ..Default::default() }) {
        Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

/// Retains another occurrence of the original finisher.
pub(crate) fn add_finisher(work: &Work) {
    STATE.lock().finishers.push_back(work.clone());
}

pub(crate) fn remove_finisher(work: &Work) {
    let removed = {
        let mut state = STATE.lock();
        let index = state.finishers.iter().position(|candidate| Arc::ptr_eq(&candidate.0, &work.0));
        index.and_then(|index| state.finishers.remove(index))
    };
    drop(removed);
}

fn prepare_wait() -> Result<(), CallbackFailure> {
    let handler = handler(&mut STATE.lock())?;
    let mut state = STATE.lock();
    if handler.handler().has_messages(1, None) {
        handler.handler().remove_messages(1);
    }
    state.can_delay = false;
    Ok(())
}

struct RestoreDelay;
impl Drop for RestoreDelay {
    fn drop(&mut self) {
        STATE.lock().can_delay = true;
    }
}

fn finishers() -> Result<(), CallbackFailure> {
    let _restore = RestoreDelay;
    loop {
        let next = STATE.lock().finishers.pop_front();
        match next {
            Some(work) => work.run()?,
            None => return Ok(()),
        }
    }
}

fn wall_millis() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(time) => time.as_millis() as i64,
        Err(time) => -(time.duration().as_millis() as i64),
    }
}

fn record_wait(start: i64) {
    let mut state = STATE.lock();
    let now = wall_millis();
    let elapsed = now.wrapping_sub(start);
    if elapsed <= 0 { return; }
    let value = elapsed as i32; // Long.intValue, including overflow, before histogram bucketing.
    let bucket = if value <= 0 { 0 } else { (32 - value.leading_zeros()).min(15) as usize };
    state.histogram[bucket] = state.histogram[bucket].wrapping_add(1);
    state.waits = state.waits.wrapping_add(1);
    if state.waits % 1024 == 0 || elapsed > 512 {
        let entries: Vec<String> = state.histogram.iter().enumerate().map(|(i, count)| {
            if i == 15 { format!(">={}: {count}", 1 << (i - 1)) } else { format!("<{}: {count}", 1 << i) }
        }).collect();
        let message = CString::new(format!("waited: [{}]", entries.join(", "))).unwrap();
        extern "C" { fn __android_log_write(priority: i32, tag: *const libc::c_char, message: *const libc::c_char) -> i32; }
        unsafe { __android_log_write(3, b"QueuedWork\0".as_ptr().cast(), message.as_ptr()); }
    }
}

/// Waits on the original caller under its existing disk-write policy.
pub(crate) fn wait_to_finish() -> Result<(), CallbackFailure> {
    let start = wall_millis();
    prepare_wait()?;
    let policy = NativeStrictMode::allow_thread_disk_writes().map_err(CallbackFailure::new)?;
    let work = process_pending();
    policy.finish().map_err(CallbackFailure::new)?;
    // Work failure exits before the finisher's delay restoration.
    work?;
    finishers()?;
    record_wait(start);
    Ok(())
}
