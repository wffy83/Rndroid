// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher3's original process class-static executors, in declaration order.
//! The HandlerThread/ThreadPoolExecutor state remains in the shared Core/Framework.
use super::looper_executor::LooperExecutor;
use native_handler_runtime::{callback_failure_from_io, CallbackFailure, HandlerThread, Looper};
use native_thread_pool_executor_client::FixedThreadPool;
use std::sync::Arc;

pub struct Executors {
    pub thread_pool: FixedThreadPool,
    pub main: LooperExecutor,
    pub ui_helper: LooperExecutor,
    pub model: LooperExecutor,
}

impl Executors {
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        let pool_size = native_runtime_shutdown_client::available_processors()
            .map_err(CallbackFailure::new)?.max(2);
        // SAFETY: this original class initializer is called on an attached real
        // Android Thread; DefaultThreadFactory selects that Thread's actual group.
        let thread_pool = unsafe { FixedThreadPool::lbq_with_default_factory(
            pool_size, pool_size, 1_000_000_000) }.map_err(|error|error.into_original()
                .unwrap_or_else(||crate::boundary("original TPE constructor failure metadata unavailable")))?;
        let main_queue = Looper::main_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let main = LooperExecutor::from_queue(&main_queue)?;
        let ui_thread = Arc::new(HandlerThread::start("UiThreadHelper", -2)
            .map_err(callback_failure_from_io)?);
        let ui_helper = LooperExecutor::from_handler_thread(ui_thread)?;
        let model_thread = Arc::new(HandlerThread::start("launcher-loader", 0)
            .map_err(callback_failure_from_io)?);
        let model = LooperExecutor::from_handler_thread(model_thread)?;
        Ok(Arc::new(Self { thread_pool, main, ui_helper, model }))
    }
}
