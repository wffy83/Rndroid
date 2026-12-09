// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher's original MainThreadInitializedObject, with the real MAIN executor
//! and shared CoreOj FutureTask for its blocking off-main get path.
use native_application_client::InwardApplicationContext;
use crate::util::looper_executor::Runnable;
use native_handler_runtime::{CallbackFailure, Looper};
use std::sync::{Arc, Mutex};

pub struct MainThreadInitializedObject<T: Send + Sync + 'static> {
    provider: fn(InwardApplicationContext) -> Result<Arc<T>, CallbackFailure>,
    value: Mutex<Option<Arc<T>>>,
}

impl<T: Send + Sync + 'static> MainThreadInitializedObject<T> {
    pub fn new(provider: fn(InwardApplicationContext) -> Result<Arc<T>, CallbackFailure>) -> Self {
        Self { provider, value: Mutex::new(None) }
    }

    pub fn get_no_create(&self) -> Option<Arc<T>> {
        self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub fn get(self: &Arc<Self>, context: &InwardApplicationContext)
        -> Result<Arc<T>, CallbackFailure> {
        if let Some(value) = self.get_no_create() { return Ok(value); }
        if Looper::is_current_main_thread() {
            // Original default TraceHelper.allowIpcs has no Binder policy or
            // additional thread check. Its finally always ends this APP section.
            const APP_TRACE: u64 = 1 << 12;
            let tracing = native_trace_client::is_tag_enabled(APP_TRACE);
            if tracing {
                let name = std::any::type_name::<T>();
                let short_name = name.rsplit("::").next().unwrap_or(name);
                native_trace_client::trace_begin(APP_TRACE, Some(short_name));
            }
            let value = (self.provider)(context.clone());
            if tracing {
                native_trace_client::trace_end(APP_TRACE);
            }
            let value = value?;
            let retired = self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .replace(value.clone());
            drop(retired);
            return Ok(value);
        }

        let application = context.rooted()?;
        let source = application.shared_application_reference();
        // Referencing MAIN_EXECUTOR initializes Executors only on this original
        // off-main branch; a main-thread cold get must not start its threads early.
        let main = crate::image::class_fields()?.executors(context)?.main.clone();
        let result = Arc::new(Mutex::new(None));
        let object = self.clone();
        let context = context.clone();
        let output = result.clone();
        let future = main.submit(Runnable::new(move || {
            let value = object.get(&context)?;
            *output.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(value);
            Ok(())
        }), &source)?;
        match future.get() {
            Ok(_null_result) => {
                let value = result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                // Only initialize<T> can complete this private Future normally.
                Ok(value.expect("normal MainThreadInitializedObject Future published its result"))
            }
            Err(error) => {
                let caught = error.is_interrupted() || error.is_execution();
                let original = error.into_callback_failure();
                if caught { Err(native_throwable_sdk::runtime_exception_declared_cause(
                    "java.lang.RuntimeException", &original)) }
                else { Err(original) }
            }
        }
    }
}
