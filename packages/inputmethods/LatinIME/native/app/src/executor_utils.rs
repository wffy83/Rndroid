// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/utils/ExecutorUtils.java
// Copyright (C) 2014 The Android Open Source Project

//! ExecutorUtils' original two named, lazy single-thread scheduled executors.
//! Tasks remain in the shared ScheduledThreadPoolExecutor/FutureTask/Thread
//! owners; no APP queue, timer, worker or scheduling state is introduced.
use super::latin_ime::{invariant, LatinContext};
use native_application_abi::{DeclaredReferenceClass, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_thread_client::{Thread, ThreadTarget};
use native_thread_pool_executor_client::{ScheduledThreadPool, set_uncaught_exception_handler,
    thread_construction_failure};
use std::sync::Mutex;
use once_cell::sync::OnceCell;

// These are the original sKeyboardExecutorService/sSpellingExecutorService
// fields, not per-Service pools. Initialization preserves their source order
// and any already assigned pool if the later constructor fails.
#[derive(Default)]
struct Executors {
    keyboard: Option<ScheduledThreadPool>,
    spelling: Option<ScheduledThreadPool>,
    initialization_error: Option<CallbackFailure>,
}
static EXECUTORS: OnceCell<Mutex<Executors>> = OnceCell::new();

static HANDLER_CLASS: DeclaredReferenceClass = DeclaredReferenceClass::new();

struct ExecutorFactory {
    name: &'static str,
    application: SharedReference,
}

impl ExecutorFactory {
    fn new_thread(&self, worker: ThreadTarget) -> Result<Thread, CallbackFailure> {
        let name: Vec<u16> = "ExecutorUtils".encode_utf16().collect();
        let thread = Thread::with_target(&name, 0, worker, Some(&self.application))
            .map_err(|error| thread_construction_failure(error, |_|
                invariant("original Thread construction failure has no Throwable readout")))?;

        let tag: Vec<u16> = format!("{}-Worker", self.name).encode_utf16().collect();
        let class_name = "com.android.inputmethod.latin.utils.ExecutorUtils$ExecutorFactory$1"
            .encode_utf16().collect();
        set_uncaught_exception_handler(&thread, &self.application, &HANDLER_CLASS, class_name,
            move |_, throwable| native_log_output::write_failure_throwable(
                native_log_output::MAIN, 5, &tag, &[], throwable).map(|_| ()));
        Ok(thread)
    }
}

fn new_executor(name: &'static str, application: &SharedReference)
    -> Result<ScheduledThreadPool, CallbackFailure> {
    let factory = ExecutorFactory { name, application: application.clone() };
    // Core size one is the original newSingleThreadScheduledExecutor constructor.
    ScheduledThreadPool::with_thread_factory(1, application, move |worker| factory.new_thread(worker))
        .map_err(|_| invariant("original single-thread scheduled pool rejected its valid core size"))
}

fn keyboard(application: &SharedReference) -> Result<ScheduledThreadPool, CallbackFailure> {
    let mut fields = EXECUTORS.get_or_init(|| Mutex::new(Executors::default()))
        .lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(error) = &fields.initialization_error { return Err(error.clone()); }
    let result: Result<(), CallbackFailure> = (|| {
        if fields.keyboard.is_none() { fields.keyboard = Some(new_executor("Keyboard", application)?); }
        if fields.spelling.is_none() { fields.spelling = Some(new_executor("Spelling", application)?); }
        Ok(())
    })();
    if let Err(error) = result {
        fields.initialization_error = Some(error.clone());
        return Err(error);
    }
    Ok(fields.keyboard.as_ref().expect("original static Keyboard pool initialized").clone())
}

pub(crate) fn execute_keyboard<F>(context: LatinContext, body: F) -> Result<(), CallbackFailure>
where F: Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static {
    let application = context.application_shared_source()?.clone();
    let pool = keyboard(&application)?;
    // The original Runnable retains the complete Dictionary/Service through release.
    pool.execute_runnable(&application, move || {
        let _service = &context;
        body()
    }).map_err(|error| error.into_callback_failure().unwrap_or_else(||
        invariant("original scheduled executor rejection Throwable is not paired")))
}
