// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Permission owner's typed adapter to AOSP's process-shared `PermissionThread`.
//!
//! `com.android.server.PermissionThread` owns the one
//! `ServiceThread("android.perm", THREAD_PRIORITY_DEFAULT, true)` in system_server. This module
//! owns only PermissionController's typed timeout events; it never creates, quits, or joins that
//! shared thread.

use super::one_time::OneTimePermissionTimeoutSink;
use native_framework::native_handler_runtime::{
    Handler, HandlerError, MessageOptions, ObjectToken, TypedEventDispatcher, TypedHandler,
};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const WHAT_NOTIFY_ONE_TIME_PERMISSION_SESSION_TIMEOUT: i32 = 1;

#[derive(Clone, Debug, Eq, PartialEq)]
enum PermissionEvent {
    NotifyOneTimePermissionSessionTimeout { user_id: u32, package_name: String },
}

#[derive(Default)]
struct QueueState {
    pending_events: usize,
    quitting: bool,
    diagnostics: Vec<PermissionThreadDiagnostic>,
}

struct Shared {
    queue: Mutex<QueueState>,
    timeout_sink: Mutex<Option<Arc<dyn OneTimePermissionTimeoutSink>>>,
}

/// Failure retained by the Permission adapter for product-host diagnostics.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PermissionThreadDiagnostic {
    /// PermissionController rejected an asynchronously dispatched timeout notification.
    TimeoutNotificationFailed {
        /// Android user containing the package.
        user_id: u32,
        /// Package whose one-time grant expired.
        package_name: String,
        /// PermissionController diagnostic.
        error: String,
    },
}

/// Error returned when posting to the shared `android.perm` Handler.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionThreadQueueError {
    /// This owner adapter or the process-shared Handler has begun shutdown.
    QueueClosed,
}

impl fmt::Display for PermissionThreadQueueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QueueClosed => formatter.write_str("android.perm queue has quit"),
        }
    }
}

impl std::error::Error for PermissionThreadQueueError {}

/// Cloneable typed producer for PermissionController work on `android.perm`.
#[derive(Clone)]
pub struct PermissionThreadHandle {
    shared: Arc<Shared>,
    handler: TypedHandler<PermissionEvent>,
    owner_token: ObjectToken,
}

impl PermissionThreadHandle {
    /// Posts the PermissionController one-time-grant timeout call in global Handler FIFO order.
    pub fn notify_one_time_permission_session_timeout(
        &self,
        user_id: u32,
        package_name: impl Into<String>,
    ) -> Result<(), PermissionThreadQueueError> {
        let mut queue = lock_unpoisoned(&self.shared.queue);
        if queue.quitting {
            return Err(PermissionThreadQueueError::QueueClosed);
        }
        self.handler
            .send(
                PermissionEvent::NotifyOneTimePermissionSessionTimeout {
                    user_id,
                    package_name: package_name.into(),
                },
                MessageOptions {
                    what: WHAT_NOTIFY_ONE_TIME_PERMISSION_SESSION_TIMEOUT,
                    object_token: Some(self.owner_token),
                    ..MessageOptions::default()
                },
            )
            .map_err(map_handler_error)?;
        queue.pending_events = queue.pending_events.saturating_add(1);
        Ok(())
    }

    /// Drains retained asynchronous owner diagnostics.
    pub fn drain_diagnostics(&self) -> Vec<PermissionThreadDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.shared.queue).diagnostics)
    }
}

struct PermissionEventDispatcher {
    shared: Weak<Shared>,
}

impl TypedEventDispatcher<PermissionEvent> for PermissionEventDispatcher {
    fn dispatch(&self, event: PermissionEvent) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        {
            let mut queue = lock_unpoisoned(&shared.queue);
            queue.pending_events = queue.pending_events.saturating_sub(1);
        }
        match event {
            PermissionEvent::NotifyOneTimePermissionSessionTimeout {
                user_id,
                package_name,
            } => {
                let result = lock_unpoisoned(&shared.timeout_sink)
                    .clone()
                    .ok_or_else(|| "PermissionController timeout sink was released".to_owned())
                    .and_then(|sink| sink.notify_timeout(user_id, &package_name));
                if let Err(error) = result {
                    lock_unpoisoned(&shared.queue).diagnostics.push(
                        PermissionThreadDiagnostic::TimeoutNotificationFailed {
                            user_id,
                            package_name,
                            error,
                        },
                    );
                }
            }
        }
        release_sink_after_safe_drain(&shared);
    }
}

/// Permission-owned adapter attached to the existing process-shared `android.perm` Handler.
pub struct PermissionThreadQueue {
    handle: PermissionThreadHandle,
}

impl PermissionThreadQueue {
    /// Binds PermissionController timeout delivery to the Handler owned by PermissionThread.
    pub fn attach_handler(
        handler: Handler,
        timeout_sink: Arc<dyn OneTimePermissionTimeoutSink>,
    ) -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::new(QueueState::default()),
            timeout_sink: Mutex::new(Some(timeout_sink)),
        });
        let dispatcher: Arc<dyn TypedEventDispatcher<PermissionEvent>> =
            Arc::new(PermissionEventDispatcher {
                shared: Arc::downgrade(&shared),
            });
        Self {
            handle: PermissionThreadHandle {
                shared,
                handler: handler.typed(dispatcher),
                owner_token: ObjectToken::new(),
            },
        }
    }

    /// Returns the typed cross-thread producer; the process-shared thread remains separately owned.
    pub fn handle(&self) -> PermissionThreadHandle {
        self.handle.clone()
    }

    /// Stops only this adapter. Safe shutdown lets already-posted immediate events drain.
    pub fn quit(&self, safely: bool) {
        let release_sink = {
            let mut queue = lock_unpoisoned(&self.handle.shared.queue);
            if queue.quitting {
                return;
            }
            queue.quitting = true;
            if !safely {
                let removed = self
                    .handle
                    .handler
                    .handler()
                    .remove_callbacks_and_messages(Some(self.handle.owner_token))
                    .unwrap_or(0);
                queue.pending_events = queue.pending_events.saturating_sub(removed);
            }
            queue.pending_events == 0
        };
        if release_sink {
            *lock_unpoisoned(&self.handle.shared.timeout_sink) = None;
        }
    }
}

impl Drop for PermissionThreadQueue {
    fn drop(&mut self) {
        self.quit(false);
    }
}

fn release_sink_after_safe_drain(shared: &Shared) {
    let drained = {
        let queue = lock_unpoisoned(&shared.queue);
        queue.quitting && queue.pending_events == 0
    };
    if drained {
        *lock_unpoisoned(&shared.timeout_sink) = None;
    }
}

fn map_handler_error(_error: HandlerError) -> PermissionThreadQueueError {
    PermissionThreadQueueError::QueueClosed
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_permission_thread::PermissionThread as SharedPermissionThread;
    use std::sync::mpsc;
    use std::sync::mpsc::RecvTimeoutError;
    use std::thread;
    use std::time::{Duration, Instant};

    #[test]
    fn timeout_calls_run_fifo_on_shared_android_perm_and_post_quit_is_rejected() {
        let (sender, receiver) = mpsc::channel();
        let sender = Mutex::new(sender);
        let sink = Arc::new(move |user_id: u32, package_name: &str| {
            lock_unpoisoned(&sender)
                .send((
                    thread::current().name().unwrap_or("unnamed").to_owned(),
                    user_id,
                    package_name.to_owned(),
                ))
                .map_err(|error| error.to_string())
        });
        let owner = SharedPermissionThread::start_isolated().unwrap();
        let queue = PermissionThreadQueue::attach_handler(owner.handler(), sink);
        let handle = queue.handle();
        handle
            .notify_one_time_permission_session_timeout(10, "first")
            .unwrap();
        handle
            .notify_one_time_permission_session_timeout(10, "second")
            .unwrap();
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
            ("android.perm".to_owned(), 10, "first".to_owned())
        );
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
            ("android.perm".to_owned(), 10, "second".to_owned())
        );
        assert!(handle.drain_diagnostics().is_empty());
        queue.quit(true);
        assert_eq!(
            handle.notify_one_time_permission_session_timeout(10, "late"),
            Err(PermissionThreadQueueError::QueueClosed)
        );
        owner.shutdown_isolated(true).unwrap();
    }

    #[test]
    fn controller_failure_is_retained_by_the_owner_adapter() {
        let sink =
            Arc::new(|_user_id: u32, _package_name: &str| Err("controller unavailable".to_owned()));
        let owner = SharedPermissionThread::start_isolated().unwrap();
        let queue = PermissionThreadQueue::attach_handler(owner.handler(), sink);
        let handle = queue.handle();
        handle
            .notify_one_time_permission_session_timeout(0, "com.example")
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        let diagnostic = loop {
            if let Some(diagnostic) = handle.drain_diagnostics().into_iter().next() {
                break diagnostic;
            }
            if Instant::now() >= deadline {
                panic!("android.perm did not retain the callback failure");
            }
            thread::sleep(Duration::from_millis(5));
        };
        assert!(matches!(
            diagnostic,
            PermissionThreadDiagnostic::TimeoutNotificationFailed { .. }
        ));
        queue.quit(false);
        assert_eq!(
            handle.notify_one_time_permission_session_timeout(0, "late"),
            Err(PermissionThreadQueueError::QueueClosed)
        );
        owner.shutdown_isolated(true).unwrap();
    }

    #[test]
    fn dropping_adapter_does_not_quit_shared_android_perm() {
        let (sender, receiver) = mpsc::channel();
        let sender = Mutex::new(sender);
        let sink = Arc::new(move |_user_id: u32, _package_name: &str| {
            lock_unpoisoned(&sender)
                .send(())
                .map_err(|error| error.to_string())
        });
        let owner = SharedPermissionThread::start_isolated().unwrap();
        let queue = PermissionThreadQueue::attach_handler(owner.handler(), sink);
        let handle = queue.handle();
        drop(queue);
        assert_eq!(
            handle.notify_one_time_permission_session_timeout(0, "late"),
            Err(PermissionThreadQueueError::QueueClosed)
        );
        assert!(matches!(
            receiver.recv_timeout(Duration::from_millis(20)),
            Err(RecvTimeoutError::Disconnected)
        ));

        let (alive_sender, alive_receiver) = mpsc::channel();
        owner
            .executor()
            .execute(move || alive_sender.send(()).unwrap())
            .unwrap();
        alive_receiver.recv_timeout(Duration::from_secs(1)).unwrap();
        owner.shutdown_isolated(true).unwrap();
    }
}
