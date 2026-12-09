// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/Filter.java
//   Copyright (C) 2007 The Android Open Source Project
// frameworks/base/core/java/android/widget/Filterable.java
//   Copyright (C) 2007 The Android Open Source Project

//! android.widget.Filter and Filterable.

use super::Result;
use crate::native_handler_thread_internal::HandlerThread;
use crate::native_spannable::{PlainText, Text, TextLease};
use native_handler_runtime::{
    callback_failure_from_io, CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler,
};
use native_monitor_client::Monitor;
use native_object_sdk::Object;
use native_throwable_sdk::{has_catch_membership, CatchMembership};
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, PoisonError},
};

const FILTER_TOKEN: i32 = 0xD0D0F00D_u32 as i32;
const FINISH_TOKEN: i32 = 0xDEADBEEF_u32 as i32;
const THREAD_PRIORITY_BACKGROUND: i32 = 10;
const FINISH_DELAY_MS: u64 = 3000;
const LOG_TAG: &str = "Filter";
const FILTER_EXCEPTION: &str = "An exception occured during performFiltering()!";

type Constraint = Option<Arc<Vec<u16>>>;
type Results = Option<Arc<Mutex<FilterResults>>>;

pub(crate) trait Filterable {
    fn get_filter(&self) -> Result<Option<Arc<Filter>>>;
}

#[derive(Default)]
pub(crate) struct FilterResults {
    /// The original nullable result value. The publishing override recovers
    /// its own declared Rust value or the SDK's Object, using type identity.
    pub(crate) values: Option<Arc<dyn std::any::Any + Send + Sync>>,
    pub(crate) count: i32,
}

pub(crate) trait FilterListener: Send + Sync {
    fn on_filter_complete(&self, count: i32) -> Result<()>;
}

pub(crate) trait Delayer: Send + Sync {
    fn posting_delay(&self, constraint: Option<&dyn Text>) -> Result<i64>;
}

pub(crate) trait FilterOverrides: Send + Sync {
    fn perform_filtering(&self, constraint: Option<&[u16]>) -> Result<Results>;
    fn publish_results(
        &self,
        constraint: Option<&[u16]>,
        results: Option<&Arc<Mutex<FilterResults>>>,
    ) -> Result<()>;

    fn convert_result_to_string(&self, value: Option<&Object>) -> Result<Option<TextLease>> {
        default_result_string(value)
    }
}

#[derive(Default)]
struct State {
    worker: Option<TypedHandler<WorkerMessage>>,
    delayer: Option<Arc<dyn Delayer>>,
}

/// The caller Looper and subclass owner live with the Filter. Queued worker
/// and result messages hold only the original request, Filter and listener.
/// Handler dispatchers own no reference back to this Filter. Cancellation,
/// dispatch or queue quit retires the message and releases those references.
pub(crate) struct Filter {
    overrides: Arc<dyn FilterOverrides>,
    results: TypedHandler<PublishedResult>,
    monitor: Monitor,
    state: Mutex<State>,
}

struct Request {
    filter: Arc<Filter>,
    constraint: Constraint,
    listener: Option<Arc<dyn FilterListener>>,
}

enum WorkerMessage {
    Perform(Request),
    Finish(Arc<Filter>),
}

struct PublishedResult {
    request: Request,
    results: Results,
}

impl Filter {
    pub(crate) fn new(overrides: Arc<dyn FilterOverrides>) -> Result<Arc<Self>> {
        Ok(Self::with_result_handler(
            overrides,
            Handler::new_current()?,
        ))
    }

    pub(super) fn with_result_handler(
        overrides: Arc<dyn FilterOverrides>,
        handler: Handler,
    ) -> Arc<Self> {
        Arc::new(Self {
            overrides,
            results: handler.typed(Arc::new(ResultsHandler)),
            monitor: Monitor::new(),
            state: Mutex::default(),
        })
    }

    pub(super) fn result_handler(&self) -> &Handler {
        self.results.handler()
    }

    pub(crate) fn set_delayer(&self, delayer: Option<Arc<dyn Delayer>>) {
        let _monitor = self.monitor.enter();
        let previous = std::mem::replace(
            &mut self
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .delayer,
            delayer,
        );
        drop(previous);
    }

    pub(crate) fn filter(self: &Arc<Self>, constraint: Option<&dyn Text>) -> Result<()> {
        self.filter_with_listener(constraint, None)
    }

    pub(crate) fn filter_with_listener(
        self: &Arc<Self>,
        constraint: Option<&dyn Text>,
        listener: Option<Arc<dyn FilterListener>>,
    ) -> Result<()> {
        let _monitor = self.monitor.enter();
        if self.worker().is_none() {
            let thread = HandlerThread::start(LOG_TAG, THREAD_PRIORITY_BACKGROUND)
                .map_err(callback_failure_from_io)?;
            let queue = thread.looper_queue();
            let handler = match Handler::new_on_queue(queue.as_ref()) {
                Ok(handler) => handler,
                Err(failure) => {
                    if let Some(queue) = queue {
                        let _ = queue.quit(false);
                    }
                    return Err(failure);
                }
            };
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .worker = Some(handler.typed(Arc::new(RequestHandler)));
        }

        let delayer = self
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .delayer
            .clone();
        let delay = delayer
            .map(|delayer| delayer.posting_delay(constraint))
            .transpose()?
            .unwrap_or(0);
        let request = Request {
            filter: self.clone(),
            constraint: constraint.map(Text::string_value).transpose()?,
            listener,
        };
        let worker = self
            .worker()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        worker.handler().remove_messages(FILTER_TOKEN);
        worker.handler().remove_messages(FINISH_TOKEN);
        posted(worker.send_delayed(
            WorkerMessage::Perform(request),
            delay as u64,
            MessageOptions {
                what: FILTER_TOKEN,
                ..MessageOptions::default()
            },
        ))
    }

    pub(crate) fn convert_result_to_string(
        &self,
        value: Option<&Object>,
    ) -> Result<Option<TextLease>> {
        self.overrides.convert_result_to_string(value)
    }

    fn worker(&self) -> Option<TypedHandler<WorkerMessage>> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .worker
            .clone()
    }

    fn perform(self: &Arc<Self>, request: Request) -> Result<()> {
        let (results, failure) = match self
            .overrides
            .perform_filtering(request.constraint.as_deref().map(Vec::as_slice))
        {
            Ok(results) => (results, Ok(())),
            Err(error) if has_catch_membership(&error, CatchMembership::Exception) => (
                Some(Arc::new(Mutex::new(FilterResults::default()))),
                warn(&error),
            ),
            Err(error) => (None, Err(error)),
        };

        // RequestHandler's finally sends even when performFiltering or Log.w throws.
        posted(self.results.send(
            PublishedResult { request, results },
            MessageOptions {
                what: FILTER_TOKEN,
                ..MessageOptions::default()
            },
        ))?;
        failure?;

        let _monitor = self.monitor.enter();
        if let Some(worker) = self.worker() {
            posted(worker.send_delayed(
                WorkerMessage::Finish(self.clone()),
                FINISH_DELAY_MS,
                MessageOptions {
                    what: FINISH_TOKEN,
                    ..MessageOptions::default()
                },
            ))?;
        }
        Ok(())
    }

    fn finish(&self) -> Result<()> {
        let _monitor = self.monitor.enter();
        if let Some(worker) = self.worker() {
            worker
                .handler()
                .queue()
                .quit(false)
                .map_err(CallbackFailure::new)?;
            let previous = self
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .worker
                .take();
            drop(previous);
        }
        Ok(())
    }
}

impl Drop for Filter {
    fn drop(&mut self) {
        // An exception before the first request is posted can leave the worker
        // idle with no FINISH message. No queued Filter work remains at last drop.
        if let Some(worker) = self
            .state
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .worker
            .take()
        {
            let _ = worker.handler().queue().quit(false);
        }
    }
}

struct RequestHandler;

impl TypedEventDispatcher<WorkerMessage> for RequestHandler {
    fn dispatch(&self, message: WorkerMessage) {
        self.try_dispatch(message)
            .expect("Filter RequestHandler callback failed");
    }

    fn try_dispatch(&self, message: WorkerMessage) -> Result<()> {
        match message {
            WorkerMessage::Perform(request) => request.filter.clone().perform(request),
            WorkerMessage::Finish(filter) => filter.finish(),
        }
    }
}

struct ResultsHandler;

impl TypedEventDispatcher<PublishedResult> for ResultsHandler {
    fn dispatch(&self, result: PublishedResult) {
        self.try_dispatch(result)
            .expect("Filter ResultsHandler callback failed");
    }

    fn try_dispatch(&self, result: PublishedResult) -> Result<()> {
        let PublishedResult { request, results } = result;
        request.filter.overrides.publish_results(
            request.constraint.as_deref().map(Vec::as_slice),
            results.as_ref(),
        )?;
        if let Some(listener) = request.listener {
            let count = results.as_ref().map_or(-1, |results| {
                results.lock().unwrap_or_else(PoisonError::into_inner).count
            });
            listener.on_filter_complete(count)?;
        }
        Ok(())
    }
}

fn posted(status: std::result::Result<(), HandlerError>) -> Result<()> {
    match status {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(HandlerError::CallbackFailed(failure)) => Err(failure),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

fn warn(error: &CallbackFailure) -> Result<()> {
    #[cfg(target_os = "android")]
    {
        let tag: Vec<u16> = LOG_TAG.encode_utf16().collect();
        let message: Vec<u16> = FILTER_EXCEPTION.encode_utf16().collect();
        // The original error is retained until Log completes its Throwable read.
        unsafe {
            let exception = crate::native_handler_runtime_owner::borrowed_failure_exception_readout(
                error.borrowed_native_handle(),
            );
            crate::native_log_output::write_exception_callback_failure(
                crate::native_log_output::MAIN,
                crate::native_log_output::WARN,
                &tag,
                &message,
                exception,
            )?;
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = error;
        crate::native_log_output::warning(
            crate::native_log_output::MAIN,
            LOG_TAG,
            FILTER_EXCEPTION,
        );
    }
    Ok(())
}

pub(super) fn default_result_string(value: Option<&Object>) -> Result<Option<TextLease>> {
    let value = match value {
        Some(value) => object_string(value)?,
        None => Some(Arc::new(Vec::new())),
    };
    Ok(value.map(|value| PlainText::from_value(value).rooted()))
}

pub(super) fn object_string(value: &Object) -> Result<Constraint> {
    // API: M:java.lang.Object#toString()
    unsafe extern "C" fn receive(
        output: *mut c_void,
        text: *const u16,
        length: usize,
        present: bool,
    ) -> *mut c_void {
        if !present {
            return std::ptr::null_mut();
        }
        let mut copy = Vec::new();
        if copy.try_reserve_exact(length).is_err() {
            return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
        }
        if length != 0 {
            // ObjectText lends the original immutable UTF-16 through receiver return.
            copy.extend_from_slice(unsafe { std::slice::from_raw_parts(text, length) });
        }
        // The caller supplied this exact output slot for the synchronous receiver.
        unsafe {
            *output.cast::<Constraint>() = Some(Arc::new(copy));
        }
        std::ptr::null_mut()
    }
    let value = value.borrow();
    let mut output: Constraint = None;
    // Object retains the actual owner and class; this callback copies only the
    // returned String value and never saves the borrowed conversion input.
    let failure = unsafe {
        (value.methods().to_string)(&value, (&mut output as *mut Constraint).cast(), receive)
    };
    if failure.is_null() {
        Ok(output)
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
