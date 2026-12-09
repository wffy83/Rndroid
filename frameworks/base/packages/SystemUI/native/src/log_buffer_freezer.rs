// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original SystemUIService attachment to the bugreport-started broadcast.

use crate::broadcast_dispatcher::BroadcastDispatcher;
use crate::concurrency::executor_impl::{ExecutionToken, ExecutorImpl, Runnable};
use crate::dump_manager::DumpManager;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

const TAG: &str = "LogBufferFreezer";
const ACTION: &[&str] = &["com.android.internal.intent.action.BUGREPORT_STARTED"];
const FREEZE_DURATION_MS: i64 = 5 * 60 * 1000;

pub(crate) struct LogBufferFreezer {
    dump: Arc<DumpManager>,
    main: Arc<ExecutorImpl>,
    pending: Mutex<Option<Weak<ExecutionToken>>>,
}

impl LogBufferFreezer {
    pub(crate) fn new(dump: Arc<DumpManager>, main: Arc<ExecutorImpl>) -> Arc<Self> {
        Arc::new(Self { dump, main, pending: Mutex::new(None) })
    }

    pub(crate) fn attach(self: &Arc<Self>, broadcasts: &Arc<BroadcastDispatcher>)
        -> Result<(), CallbackFailure> {
        let freezer = self.clone();
        broadcasts.register(ACTION, true, self.main.clone(), Arc::new(move |_| {
            freezer.on_bugreport_started()
        }))?;
        // The original process-wide registration owns its receiver even after
        // SystemUIService construction returns. There is no service detach callback.
        Ok(())
    }

    fn on_bugreport_started(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let previous = lock(&self.pending).clone().and_then(|token| token.upgrade());
        if let Some(previous) = previous {
            previous.run()?;
        }
        native_log_output::info_record(native_log_output::MAIN, TAG, "Freezing log buffers");
        self.dump.freeze_buffers()?;
        let freezer = self.clone();
        let token = self.main.execute_delayed(Runnable::new(move || freezer.unfreeze()),
            FREEZE_DURATION_MS)?;
        // The queue owns the accepted token. A weak member avoids keeping the
        // runnable's Application source alive after cancellation or dispatch.
        *lock(&self.pending) = Some(Arc::downgrade(&token));
        Ok(())
    }

    fn unfreeze(&self) -> Result<(), CallbackFailure> {
        native_log_output::info_record(native_log_output::MAIN, TAG, "Unfreezing log buffers");
        *lock(&self.pending) = None;
        self.dump.unfreeze_buffers()
    }
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
