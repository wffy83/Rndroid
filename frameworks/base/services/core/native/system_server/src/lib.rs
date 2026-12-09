// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native construction boundary for Android 14's `SystemServer.run` shared Runtime setup.
//!
//! The Native process host configures system_server's existing libbinder process before starting
//! its pool, installs process-global Binder callbacks at the intervening composition boundary,
//! and then prepares the calling thread as the unquittable main Looper. No service authority or
//! additional thread is owned here.

use native_framework::native_binder_process::{BinderProcess, BinderTransactionCallbackRegistration};
use native_framework::native_process_priority::{set_can_self_background, set_current_thread_priority, PriorityError};
use native_framework::native_handler_runtime::{
    Handler, Looper, LooperError,
    MessageQueue, THREAD_PRIORITY_FOREGROUND,
};
use std::fmt;
use std::io;
use std::marker::PhantomData;
use std::rc::Rc;

/// Android 14 SystemServer main-Looper slow-dispatch threshold.
pub const SLOW_DISPATCH_THRESHOLD_MILLIS: u64 = 100;
/// Android 14 SystemServer main-Looper slow-delivery threshold.
pub const SLOW_DELIVERY_THRESHOLD_MILLIS: u64 = 200;

/// Failure while applying SystemServer's ordered shared-Runtime construction.
#[derive(Debug)]
pub enum SystemServerRuntimeError {
    /// The existing Binder process owner rejected SystemServer's pool configuration.
    BinderConfiguration(io::Error),
    /// The Binder process owner rejected the ordered transaction-callback registration phase.
    BinderCallbackRegistration(io::Error),
    /// The Binder process did not reach the complete SystemServer topology before Runtime preparation.
    BinderNotReady(io::Error),
    /// The calling system-server main thread could not enter foreground priority.
    MainThreadPriority(PriorityError),
    /// The calling thread could not become the process main Looper.
    MainLooper(LooperError),
}

impl fmt::Display for SystemServerRuntimeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BinderConfiguration(error) => {
                write!(
                    formatter,
                    "SystemServer Binder configuration failed: {error}"
                )
            }
            Self::BinderCallbackRegistration(error) => {
                write!(
                    formatter,
                    "SystemServer Binder callback registration failed: {error}"
                )
            }
            Self::BinderNotReady(error) => {
                write!(
                    formatter,
                    "SystemServer Binder process is not ready: {error}"
                )
            }
            Self::MainThreadPriority(error) => {
                write!(
                    formatter,
                    "SystemServer main-thread priority failed: {error}"
                )
            }
            Self::MainLooper(error) => {
                write!(formatter, "SystemServer main Looper failed: {error}")
            }
        }
    }
}

impl std::error::Error for SystemServerRuntimeError {}

/// One main-thread proof that system_server configured libbinder before pool startup.
///
/// Product composition owns the interval represented by this value: it installs every required
/// process-global Binder callback and then starts the pool before consuming the proof below. The
/// private field and main-thread marker prevent bypassing or moving that construction phase.
#[must_use = "the configured Binder process must register callbacks and start its pool"]
pub struct ConfiguredSystemServerBinderProcess {
    _main_thread: PhantomData<Rc<()>>,
}

impl ConfiguredSystemServerBinderProcess {
    /// Opens the sole callback-registration interval between Binder configuration and pool start.
    pub fn begin_transaction_callback_registration(
        &self,
    ) -> Result<BinderTransactionCallbackRegistration, SystemServerRuntimeError> {
        BinderProcess::begin_transaction_callback_registration()
            .map_err(SystemServerRuntimeError::BinderCallbackRegistration)
    }
}

/// SystemServer's calling-thread main Looper after ordered Binder/process initialization.
pub struct SystemServerRuntime {
    main_looper: Looper,
}

impl SystemServerRuntime {
    /// Applies API-34 system_server Binder configuration before any pool thread can exist.
    pub fn configure_binder_before_pool(
    ) -> Result<ConfiguredSystemServerBinderProcess, SystemServerRuntimeError> {
        BinderProcess::configure_system_server()
            .map_err(SystemServerRuntimeError::BinderConfiguration)?;
        Ok(ConfiguredSystemServerBinderProcess {
            _main_thread: PhantomData,
        })
    }

    /// Prepares the calling main thread after callbacks and the configured pool are live.
    pub fn prepare_after_binder_pool(
        _configured: ConfiguredSystemServerBinderProcess,
    ) -> Result<Self, SystemServerRuntimeError> {
        BinderProcess::ensure_system_server_ready()
            .map_err(SystemServerRuntimeError::BinderNotReady)?;
        set_current_thread_priority(THREAD_PRIORITY_FOREGROUND)
            .map_err(SystemServerRuntimeError::MainThreadPriority)?;
        set_can_self_background(false);
        let main_looper =
            Looper::prepare_main_thread().map_err(SystemServerRuntimeError::MainLooper)?;
        main_looper.set_slow_log_thresholds(
            SLOW_DISPATCH_THRESHOLD_MILLIS,
            SLOW_DELIVERY_THRESHOLD_MILLIS,
        );
        Ok(Self { main_looper })
    }

    /// Creates a distinct Handler on SystemServer's one process main Looper.
    pub fn main_handler(&self) -> Handler {
        Handler::new(&self.main_looper)
    }

    /// Returns SystemServer's process main MessageQueue.
    pub fn main_queue(&self) -> MessageQueue {
        self.main_looper.queue()
    }

    /// Enters the unquittable SystemServer main loop.
    pub fn run(&self) -> Result<(), LooperError> {
        self.main_looper.run()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_framework::native_binder_process::SYSTEM_SERVER_MAX_BINDER_THREADS;

    #[test]
    fn system_server_configures_before_starting_its_pool_and_main_thread() {
        let configured = SystemServerRuntime::configure_binder_before_pool().unwrap();
        let callbacks = configured
            .begin_transaction_callback_registration()
            .unwrap();
        callbacks.complete().unwrap();
        BinderProcess::start_for_app_process().unwrap();
        let runtime = SystemServerRuntime::prepare_after_binder_pool(configured).unwrap();

        assert!(BinderProcess::background_scheduling_disabled());
        assert!(BinderProcess::max_total_thread_count() >= SYSTEM_SERVER_MAX_BINDER_THREADS);
        assert!(runtime.main_queue().is_current_thread());
        assert!(runtime.main_handler().is_current_thread());
    }
}
