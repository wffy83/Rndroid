// Copyright (C) 2017 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The reached DumpHandler constructor. Its separate init does not run here.
use crate::{core_startable::NamedProvider, dump_manager::DumpManager,
    log_buffer_eulogizer::LogBufferEulogizer};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_systemui_shared::uncaught_exception_pre_handler_manager::ExceptionHandler;
use native_thread_client::{Thread, UncaughtFailure};
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, sync::Arc};
pub use native_systemui_shared::uncaught_exception_pre_handler_manager::UncaughtExceptionPreHandlerManager;

/// Same class-to-provider map supplied by the real SysUI component. Constructors
/// retain providers without dereferencing them; no synthetic empty table is chosen.
pub type StartableProviders = Arc<ReentrantMutex<RefCell<Vec<NamedProvider>>>>;
#[allow(dead_code)]
pub struct DumpHandler {
    context: InwardApplicationContext, dump: Arc<DumpManager>,
    eulogizer: Arc<LogBufferEulogizer>, startables: StartableProviders,
    pre_handler: Arc<UncaughtExceptionPreHandlerManager>,
}
impl DumpHandler {
    pub fn new(context: InwardApplicationContext, dump: Arc<DumpManager>,
        eulogizer: Arc<LogBufferEulogizer>, startables: StartableProviders,
        pre_handler: Arc<UncaughtExceptionPreHandlerManager>) -> Arc<Self> {
        Arc::new(Self { context, dump, eulogizer, startables, pre_handler })
    }

    /// Original SystemUIService dump startup registers a handler on the same
    /// Application's global pre-handler. It runs on the thread that crashed.
    pub(crate) fn init(&self) -> Result<(), CallbackFailure> {
        let application = self.context.rooted()?.application_reference();
        self.pre_handler.register_handler(Arc::new(BufferEulogy(self.eulogizer.clone())), &application)
    }
}

struct BufferEulogy(Arc<LogBufferEulogizer>);

impl ExceptionHandler for BufferEulogy {
    fn uncaught_exception(&self, _thread: Option<&Thread>, failure: &UncaughtFailure)
        -> Result<(), CallbackFailure> {
        if unsafe { failure.readout.is_exception() } {
            self.0.record(failure)?;
        }
        Ok(())
    }
}
