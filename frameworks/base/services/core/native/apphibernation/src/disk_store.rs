// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original HibernationStateDiskStore<T>: one AtomicFile and one outstanding delayed
//! ScheduledFuture per store, all using AppHibernationService's *same* single-thread executor.

use crate::native_app_hibernation_service::state::{self, HibernationProtoState};
use super::executor::{ExecuteError, ScheduledFuture, ScheduledPool};
use native_future_task_abi::{Completion, Value};
#[cfg(not(native_services_image))]
use native_thread_pool_executor_client::Runnable;
#[cfg(not(native_services_image))]
use std::ffi::c_void;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

const DISK_WRITE_DELAY_NANOS: i64 = 60_000_000_000;

enum WriteFailure {
    Allocation,
    Atomic(std::io::Error),
}

struct Pending<T> {
    states: Vec<T>,
    future: Option<ScheduledFuture>,
}

/// `HibernationStateDiskStore<T>` retains the directory's `states` AtomicFile identity.
pub(in crate::native_app_hibernation_service) struct HibernationStateDiskStore<T: HibernationProtoState> {
    path: PathBuf,
    executor: ScheduledPool,
    pending: Mutex<Pending<T>>,
}

impl<T: HibernationProtoState> HibernationStateDiskStore<T> {
    pub fn new(directory: PathBuf, executor: ScheduledPool) -> Arc<Self> {
        Arc::new(Self { path: directory.join("states"), executor,
            pending: Mutex::new(Pending { states: Vec::new(), future: None }) })
    }

    /// Called only when the owning AppHibernationService releases its final Java-equivalent
    /// reference. A queued FutureTask independently retains the store until it has run; this
    /// removes the Rust-only strong cycle after an exceptional write without cancelling work or
    /// changing the still-live service's original non-null mFuture sentinel.
    pub fn release_owner_reference(&self) {
        self.pending().future.take();
    }

    /// `scheduleWriteHibernationStates`: replace the snapshot before testing shutdown or an
    /// existing future. A queued write observes the latest replacement, not its first caller's.
    pub fn schedule_write(self: &Arc<Self>, states: Vec<T>)
        -> Result<(), ExecuteError> {
        let mut pending = self.pending();
        pending.states = states;
        if self.executor.is_shutdown() {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "HibernationStateDiskStore",
                "Scheduled executor service is shut down.");
            return Ok(());
        }
        if pending.future.is_some() {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "HibernationStateDiskStore",
                "Write already scheduled. Skipping schedule.");
            return Ok(());
        }
        #[cfg(native_services_image)]
        {
            let store = Arc::clone(self);
            pending.future = Some(self.executor.schedule_runnable(
                move || store.write_result(), DISK_WRITE_DELAY_NANOS,
            )?);
        }
        #[cfg(not(native_services_image))]
        {
            unsafe extern "C" fn invoke<T: HibernationProtoState>(context: *mut c_void,
                _thread: *const c_void) -> Completion {
                (&*context.cast::<Arc<HibernationStateDiskStore<T>>>()).write_result()
            }
            unsafe extern "C" fn release<T: HibernationProtoState>(context: *mut c_void) {
                drop(Box::from_raw(context.cast::<Arc<HibernationStateDiskStore<T>>>()));
            }
            let runnable = Runnable { context: Box::into_raw(Box::new(Arc::clone(self))).cast(),
                invoke: invoke::<T>, release: release::<T> };
            pending.future = Some(unsafe { self.executor.schedule(runnable, DISK_WRITE_DELAY_NANOS)? });
        }
        Ok(())
    }

    /// `readHibernationStates`: base File.exists is checked before AtomicFile.openRead, so a
    /// lone legacy .bak does not become a fabricated stored list. File I/O is caught/logged as
    /// null; ProtoInput runtime parsing errors keep their distinct original failure path.
    pub fn read(&self) -> Result<Option<Vec<T>>, Box<dyn std::error::Error + Send + Sync>> {
        // Java readHibernationStates is synchronized on this DiskStore, the same receiver as
        // scheduleWriteHibernationStates/writeHibernationStates. Hold it through existence,
        // AtomicFile.openRead and protobuf parsing; a concurrent write cannot interleave.
        let _pending = self.pending();
        if !self.path.exists() { return Ok(None); }
        let mut input = match native_framework::native_atomic_file::open_atomic_read(&self.path) {
            Ok(input) => input,
            Err(error) if native_framework::native_atomic_file::is_io_error(&error) => {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "HibernationStateDiskStore",
                    &format!("Failed to read states protobuf: {error}"));
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        if let Err(error) = input.read_to_end(&mut bytes) {
            if native_framework::native_atomic_file::is_io_error(&error) {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "HibernationStateDiskStore",
                    &format!("Failed to read states protobuf: {error}"));
                return Ok(None);
            }
            return Err(error.into());
        }
        state::decode(&bytes).map(Some).map_err(Into::into)
    }

    fn pending(&self) -> MutexGuard<'_, Pending<T>> {
        self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn write_result(&self) -> Completion {
        match self.write_pending() {
            Ok(()) => Completion::normal(Value::null()),
            Err(WriteFailure::Allocation) => super::disk_exception::out_of_memory(),
            Err(WriteFailure::Atomic(error)) => super::disk_exception::unclassified_atomic(error),
        }
    }

    fn write_pending(&self) -> Result<(), WriteFailure> {
        let mut pending = self.pending();
        self.write_state_proto(&pending.states)?;
        pending.states.clear();
        pending.future = None;
        Ok(())
    }

    fn write_state_proto(&self, states: &[T]) -> Result<(), WriteFailure> {
        let (mut output, _) = match native_framework::native_atomic_file::start_atomic_write(&self.path) {
            Ok(value) => value,
            Err(error) => {
                if !native_framework::native_atomic_file::is_io_error(&error) {
                    return Err(WriteFailure::Atomic(error));
                }
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "HibernationStateDiskStore",
                    &format!("Failed to start write to states protobuf: {error}"));
                return Ok(());
            }
        };
        let result: Result<(), String> = match state::encode(states) {
            Ok(bytes) => match output.write_all(&bytes).and_then(|()| output.flush()) {
                Ok(()) => Ok(()),
                Err(error) if native_framework::native_atomic_file::is_io_error(&error)
                    || native_framework::native_atomic_file::is_runtime_exception(&error) => Err(error.to_string()),
                Err(error) => return Err(WriteFailure::Atomic(error)),
            },
            Err(native_framework::native_proto_output::Error::Encoding) =>
                Err("ProtoOutputStream encoding failed".to_owned()),
            // Error extends Throwable but not Exception. Do not call failWrite or reset the
            // scheduled FutureTask sentinel; FutureTask captures this exceptional completion.
            Err(native_framework::native_proto_output::Error::Allocation) =>
                return Err(WriteFailure::Allocation),
        };
        if let Err(error) = result {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "HibernationStateDiskStore",
                    &format!("Failed to finish write to states protobuf: {error}"));
            let _ = native_framework::native_atomic_file::fail_atomic_write(&self.path, &output);
            return Ok(());
        }
        if let Err(error) = native_framework::native_atomic_file::finish_atomic_write(&self.path, &output) {
            if !native_framework::native_atomic_file::is_io_error(&error)
                && !native_framework::native_atomic_file::is_runtime_exception(&error) {
                return Err(WriteFailure::Atomic(error));
            }
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "HibernationStateDiskStore",
                &format!("Failed to finish write to states protobuf: {error}"));
            let _ = native_framework::native_atomic_file::fail_atomic_write(&self.path, &output);
        }
        Ok(())
    }
}
