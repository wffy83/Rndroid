// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! Legacy typed conformance adapter over the process-shared `android.bg` MessageQueue.
//!
//! The active PMS path uses Package Settings' locks and Handlers. This older adapter also takes
//! the same Permission-module persistence interface explicitly; it owns no file implementation
//! or factory fallback. Its isolated tests do not establish the active PMS lifecycle.

use native_handler_runtime::{
    uptime_millis, CallbackFailure, Handler, HandlerError, Looper, LooperError, MessageOptions, ObjectToken,
    PollResult, TypedEventDispatcher, TypedHandler,
};
use native_permission_client::RuntimePermissionSnapshotCompletion;
pub use native_permission_client::{
    PersistenceScheduleError, RuntimePermissionSnapshotRequest, RuntimePermissionSnapshotSink,
};
use native_permission_persistence::{
    RuntimePermissionsDocument, RuntimePermissionsPersistence,
};
use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const WRITE_DELAY_MIN_MILLIS: u64 = 700;
const WRITE_DELAY_SPAN_MILLIS: u64 = 600;
const MAX_WRITE_DELAY_MILLIS: u64 = 2_000;
const WHAT_REQUEST_SNAPSHOT: i32 = 1;
const WHAT_PERSIST_PENDING: i32 = 2;

static JITTER_STATE: AtomicU64 = AtomicU64::new(0x9e37_79b9_7f4a_7c15);

/// Asynchronous failure retained for owner diagnostics instead of being lost on `android.bg`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PersistenceDiagnostic {
    /// PackageManagerBg rejected a snapshot request.
    SnapshotRequestFailed {
        /// Android user whose state was requested.
        user_id: u32,
        /// Package owner diagnostic.
        error: String,
    },
    /// Main runtime-permission persistence failed.
    WriteFailed {
        /// Android user whose state failed to commit.
        user_id: u32,
        /// I/O diagnostic.
        error: String,
    },
    /// Main committed, but reserve-copy or fs-verity best-effort work failed.
    PostCommitWarning {
        /// Android user whose main state committed.
        user_id: u32,
        /// Reserve-copy or fs-verity diagnostic.
        error: String,
    },
}

/// Error returned by isolated conformance-test dispatch helpers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuntimePermissionPersistenceQueueError {
    /// Dispatch was attempted from a thread other than the attached Looper owner.
    WrongThread,
    /// The generic shared Runtime reported a libutils polling failure.
    PollFailed,
    /// The queue is attached to a real owner thread and has no local polling capability.
    LooperUnavailable,
}

impl std::fmt::Display for RuntimePermissionPersistenceQueueError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongThread => formatter
                .write_str("runtime-permission persistence dispatched off shared android.bg"),
            Self::PollFailed => formatter.write_str("shared android.bg Looper poll failed"),
            Self::LooperUnavailable => {
                formatter.write_str("shared android.bg Looper is owned by ActivityManager")
            }
        }
    }
}

impl std::error::Error for RuntimePermissionPersistenceQueueError {}

/// Result of one isolated shared-`android.bg` poll/dispatch iteration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuntimePermissionPersistencePollResult {
    /// One due Permission event was dispatched.
    Dispatched,
    /// libutils woke without a due Permission event.
    Woken,
    /// This Permission adapter completed shutdown; the shared thread remains separately owned.
    Quit,
}

#[derive(Clone, Debug)]
enum SnapshotEvent {
    Request { user_id: u32 },
}

#[derive(Clone, Copy, Debug)]
enum PersistenceEvent {
    PersistPending,
}

#[derive(Default)]
struct QueueState {
    pending_documents: BTreeMap<u32, RuntimePermissionsDocument>,
    initial_mutations: BTreeMap<u32, u64>,
    pending_events: usize,
    dispatched_events: u64,
    quitting: bool,
    diagnostics: Vec<PersistenceDiagnostic>,
}

impl QueueState {
    fn snapshot_deadline(&mut self, user_id: u32, now: u64, delay: u64) -> u64 {
        if let Some(initial) = self.initial_mutations.get(&user_id).copied() {
            let latest = initial.saturating_add(MAX_WRITE_DELAY_MILLIS);
            if now.saturating_sub(initial) >= MAX_WRITE_DELAY_MILLIS {
                now
            } else {
                now.saturating_add(delay).min(latest)
            }
        } else {
            self.initial_mutations.insert(user_id, now);
            now.saturating_add(delay)
        }
    }
}

struct Shared {
    queue: Mutex<QueueState>,
    persistence_lock: Mutex<()>,
    persistence: Arc<dyn RuntimePermissionsPersistence>,
    snapshot_sink: Mutex<Option<Arc<dyn RuntimePermissionSnapshotSink>>>,
}

/// Cloneable producer for Permission's two owner-specific Handlers on `android.bg`.
#[derive(Clone)]
pub struct RuntimePermissionPersistenceHandle {
    shared: Arc<Shared>,
    snapshot_handler: TypedHandler<SnapshotEvent>,
    persistence_handler: TypedHandler<PersistenceEvent>,
    snapshot_owner_token: ObjectToken,
    persistence_owner_token: ObjectToken,
}

impl RuntimePermissionPersistenceHandle {
    /// Debounces one user's write by Android 14's 700–1299 ms jitter window.
    pub fn schedule_write(&self, user_id: u32) -> Result<(), PersistenceScheduleError> {
        self.schedule_write_after(user_id, next_write_delay_millis())
    }

    /// Whether a debounced PackageManagerBg snapshot request is queued for one user.
    pub fn is_write_scheduled(&self, user_id: u32) -> bool {
        lock_queue(&self.shared)
            .initial_mutations
            .contains_key(&user_id)
    }

    /// Cancels a user's pending debounce, as required when that Android user is removed.
    pub fn cancel_user(&self, user_id: u32) {
        let mut queue = lock_queue(&self.shared);
        let removed = self
            .snapshot_handler
            .handler()
            .remove_equal_messages(WHAT_REQUEST_SNAPSHOT, Some(u64::from(user_id)))
            .unwrap_or(0);
        queue.pending_events = queue.pending_events.saturating_sub(removed);
        queue.initial_mutations.remove(&user_id);
        queue.pending_documents.remove(&user_id);
    }

    /// Performs the synchronous AOSP write variant on the caller thread.
    pub fn write_sync(
        &self,
        user_id: u32,
        document: &RuntimePermissionsDocument,
    ) -> Result<(), CallbackFailure> {
        self.cancel_user(user_id);
        let _persistence = lock_unpoisoned(&self.shared.persistence_lock);
        self.shared.persistence.write_for_user(document, user_id)
    }

    /// Drains accumulated asynchronous diagnostics.
    pub fn drain_diagnostics(&self) -> Vec<PersistenceDiagnostic> {
        std::mem::take(&mut lock_queue(&self.shared).diagnostics)
    }

    fn schedule_write_after(
        &self,
        user_id: u32,
        delay_millis: u64,
    ) -> Result<(), PersistenceScheduleError> {
        let now = uptime_millis();
        let mut queue = lock_queue(&self.shared);
        if queue.quitting {
            return Err(PersistenceScheduleError::QueueClosed);
        }
        let removed = self
            .snapshot_handler
            .handler()
            .remove_equal_messages(WHAT_REQUEST_SNAPSHOT, Some(u64::from(user_id)))
            .unwrap_or(0);
        queue.pending_events = queue.pending_events.saturating_sub(removed);
        let deadline = queue.snapshot_deadline(user_id, now, delay_millis);
        if let Err(error) = self.snapshot_handler.send_at_time(
            SnapshotEvent::Request { user_id },
            deadline,
            MessageOptions {
                what: WHAT_REQUEST_SNAPSHOT,
                object_token: Some(self.snapshot_owner_token),
                object_equality_key: Some(u64::from(user_id)),
                ..MessageOptions::default()
            },
        ) {
            queue.initial_mutations.remove(&user_id);
            return Err(map_handler_error(error));
        }
        queue.pending_events = queue.pending_events.saturating_add(1);
        Ok(())
    }

    fn quit(&self, _safely: bool) {
        let mut queue = lock_queue(&self.shared);
        if queue.quitting {
            return;
        }
        queue.quitting = true;
        let removed_snapshots = self
            .snapshot_handler
            .handler()
            .remove_callbacks_and_messages(Some(self.snapshot_owner_token))
            .unwrap_or(0);
        let removed_persistence = self
            .persistence_handler
            .handler()
            .remove_callbacks_and_messages(Some(self.persistence_owner_token))
            .unwrap_or(0);
        queue.pending_events = queue
            .pending_events
            .saturating_sub(removed_snapshots.saturating_add(removed_persistence));
        queue.initial_mutations.clear();
        queue.pending_documents.clear();
    }

}

struct SnapshotCompletion {
    user_id: u32,
    shared: Weak<Shared>,
    handler: TypedHandler<PersistenceEvent>,
    owner_token: ObjectToken,
}

impl RuntimePermissionSnapshotCompletion for SnapshotCompletion {
    fn submit(
        self: Box<Self>,
        document: RuntimePermissionsDocument,
    ) -> Result<(), PersistenceScheduleError> {
        let shared = self
            .shared
            .upgrade()
            .ok_or(PersistenceScheduleError::WorkerUnavailable)?;
        let mut queue = lock_queue(&shared);
        if queue.quitting {
            return Err(PersistenceScheduleError::QueueClosed);
        }
        queue.pending_documents.insert(self.user_id, document);
        if let Err(error) = self.handler.send(
            PersistenceEvent::PersistPending,
            MessageOptions {
                what: WHAT_PERSIST_PENDING,
                object_token: Some(self.owner_token),
                ..MessageOptions::default()
            },
        ) {
            queue.pending_documents.remove(&self.user_id);
            return Err(map_handler_error(error));
        }
        queue.pending_events = queue.pending_events.saturating_add(1);
        Ok(())
    }
}

struct SnapshotEventDispatcher {
    shared: Weak<Shared>,
    persistence_handler: TypedHandler<PersistenceEvent>,
    persistence_owner_token: ObjectToken,
}

impl TypedEventDispatcher<SnapshotEvent> for SnapshotEventDispatcher {
    fn dispatch(&self, event: SnapshotEvent) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let SnapshotEvent::Request { user_id } = event;
        let sink = {
            let mut queue = lock_queue(&shared);
            queue.pending_events = queue.pending_events.saturating_sub(1);
            queue.dispatched_events = queue.dispatched_events.saturating_add(1);
            queue.initial_mutations.remove(&user_id);
            lock_unpoisoned(&shared.snapshot_sink).clone()
        };
        let request = RuntimePermissionSnapshotRequest::new(
            user_id,
            Box::new(SnapshotCompletion {
                user_id,
                shared: Arc::downgrade(&shared),
                handler: self.persistence_handler.clone(),
                owner_token: self.persistence_owner_token,
            }),
        );
        let result = sink
            .ok_or_else(|| "PackageManagerBg snapshot sink was released".to_owned())
            .and_then(|sink| sink.request_runtime_permission_snapshot(request));
        if let Err(error) = result {
            lock_queue(&shared)
                .diagnostics
                .push(PersistenceDiagnostic::SnapshotRequestFailed { user_id, error });
        }
    }
}

struct PersistenceEventDispatcher {
    shared: Weak<Shared>,
}

impl TypedEventDispatcher<PersistenceEvent> for PersistenceEventDispatcher {
    fn dispatch(&self, event: PersistenceEvent) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        {
            let mut queue = lock_queue(&shared);
            queue.pending_events = queue.pending_events.saturating_sub(1);
            queue.dispatched_events = queue.dispatched_events.saturating_add(1);
        }
        match event {
            PersistenceEvent::PersistPending => persist_pending(&shared),
        }
    }
}

/// Permission adapter attached to the already-existing process-shared `android.bg` Looper.
pub struct RuntimePermissionPersistenceQueue {
    handle: RuntimePermissionPersistenceHandle,
    test_looper: Option<Looper>,
}

impl RuntimePermissionPersistenceQueue {
    /// Creates Settings' two distinct Handlers on ActivityManager's shared BackgroundThread.
    pub fn attach_handler(
        background_handler: Handler,
        persistence: Arc<dyn RuntimePermissionsPersistence>,
        snapshot_sink: Arc<dyn RuntimePermissionSnapshotSink>,
    ) -> Self {
        Self::attach_handler_with_test_looper(background_handler, persistence, snapshot_sink, None)
    }

    /// Creates an isolated current-thread Looper for conformance tests only.
    #[doc(hidden)]
    pub fn attach_current_thread(
        persistence: Arc<dyn RuntimePermissionsPersistence>,
        snapshot_sink: Arc<dyn RuntimePermissionSnapshotSink>,
    ) -> io::Result<Self> {
        let looper = Looper::prepare_current_thread()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let background_handler = Handler::with_options(&looper, false, true);
        Ok(Self::attach_handler_with_test_looper(
            background_handler,
            persistence,
            snapshot_sink,
            Some(looper),
        ))
    }

    fn attach_handler_with_test_looper(
        background_handler: Handler,
        persistence: Arc<dyn RuntimePermissionsPersistence>,
        snapshot_sink: Arc<dyn RuntimePermissionSnapshotSink>,
        test_looper: Option<Looper>,
    ) -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::new(QueueState::default()),
            persistence_lock: Mutex::new(()),
            persistence,
            snapshot_sink: Mutex::new(Some(snapshot_sink)),
        });
        // Settings.java constructs two distinct Handler identities from BackgroundThread's one
        // Looper. Removal by user on MyHandler must never touch PersistenceHandler messages.
        let snapshot_handler = background_handler.create_handler(false, false);
        let persistence_handler = background_handler.create_handler(false, false);
        let persistence_owner_token = ObjectToken::new();
        let persistence_dispatcher: Arc<dyn TypedEventDispatcher<PersistenceEvent>> =
            Arc::new(PersistenceEventDispatcher {
                shared: Arc::downgrade(&shared),
            });
        let persistence_handler = persistence_handler.typed(persistence_dispatcher);
        let snapshot_dispatcher: Arc<dyn TypedEventDispatcher<SnapshotEvent>> =
            Arc::new(SnapshotEventDispatcher {
                shared: Arc::downgrade(&shared),
                persistence_handler: persistence_handler.clone(),
                persistence_owner_token,
            });
        let snapshot_handler = snapshot_handler.typed(snapshot_dispatcher);
        Self {
            handle: RuntimePermissionPersistenceHandle {
                shared,
                snapshot_handler,
                persistence_handler,
                snapshot_owner_token: ObjectToken::new(),
                persistence_owner_token,
            },
            test_looper,
        }
    }

    /// Returns the cross-thread typed producer.
    pub fn handle(&self) -> RuntimePermissionPersistenceHandle {
        self.handle.clone()
    }

    /// Dispatches all currently due events on an isolated conformance Looper.
    pub fn dispatch_ready(&self) -> Result<usize, RuntimePermissionPersistenceQueueError> {
        self.ensure_owner_thread()?;
        let looper = self
            .test_looper
            .as_ref()
            .ok_or(RuntimePermissionPersistenceQueueError::LooperUnavailable)?;
        let before = lock_queue(&self.handle.shared).dispatched_events;
        while let PollResult::Dispatched = looper.poll_once(0).map_err(map_looper_error)? {}
        let after = lock_queue(&self.handle.shared).dispatched_events;
        Ok(after.saturating_sub(before) as usize)
    }

    /// Polls one isolated conformance Looper iteration.
    pub fn poll_once(
        &self,
        maximum_wait_millis: i32,
    ) -> Result<RuntimePermissionPersistencePollResult, RuntimePermissionPersistenceQueueError>
    {
        self.ensure_owner_thread()?;
        let (before, quit) = {
            let queue = lock_queue(&self.handle.shared);
            (
                queue.dispatched_events,
                queue.quitting && queue.pending_events == 0,
            )
        };
        if quit {
            return Ok(RuntimePermissionPersistencePollResult::Quit);
        }
        let looper = self
            .test_looper
            .as_ref()
            .ok_or(RuntimePermissionPersistenceQueueError::LooperUnavailable)?;
        match looper
            .poll_once(maximum_wait_millis)
            .map_err(map_looper_error)?
        {
            PollResult::Quit => Ok(RuntimePermissionPersistencePollResult::Quit),
            PollResult::Woken => Ok(RuntimePermissionPersistencePollResult::Woken),
            PollResult::Dispatched => {
                let after = lock_queue(&self.handle.shared).dispatched_events;
                if after > before {
                    Ok(RuntimePermissionPersistencePollResult::Dispatched)
                } else {
                    Ok(RuntimePermissionPersistencePollResult::Woken)
                }
            }
        }
    }

    /// Stops only Permission's adapters; it never quits or joins shared `android.bg`.
    pub fn quit(&self, safely: bool) {
        self.handle.quit(safely);
        *lock_unpoisoned(&self.handle.shared.snapshot_sink) = None;
    }

    fn ensure_owner_thread(&self) -> Result<(), RuntimePermissionPersistenceQueueError> {
        if self.handle.snapshot_handler.handler().is_current_thread() {
            Ok(())
        } else {
            Err(RuntimePermissionPersistenceQueueError::WrongThread)
        }
    }
}

impl Drop for RuntimePermissionPersistenceQueue {
    fn drop(&mut self) {
        self.quit(false);
    }
}

fn persist_pending(shared: &Shared) {
    let pending = {
        let mut queue = lock_queue(shared);
        std::mem::take(&mut queue.pending_documents)
    };
    let _persistence = lock_unpoisoned(&shared.persistence_lock);
    for (user_id, document) in pending {
        match shared.persistence.write_for_user(&document, user_id) {
            Ok(()) => {},
            Err(error) => lock_queue(shared)
                .diagnostics
                .push(PersistenceDiagnostic::WriteFailed {
                    user_id,
                    error: error.to_string(),
                }),
        }
    }
}

fn next_write_delay_millis() -> u64 {
    let value = JITTER_STATE.fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed);
    let mixed = value ^ (value >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    WRITE_DELAY_MIN_MILLIS + mixed % WRITE_DELAY_SPAN_MILLIS
}

fn map_handler_error(_error: HandlerError) -> PersistenceScheduleError {
    PersistenceScheduleError::QueueClosed
}

fn map_looper_error(error: LooperError) -> RuntimePermissionPersistenceQueueError {
    match error {
        LooperError::WrongThread => RuntimePermissionPersistenceQueueError::WrongThread,
        _ => RuntimePermissionPersistenceQueueError::PollFailed,
    }
}

fn lock_queue(shared: &Shared) -> MutexGuard<'_, QueueState> {
    lock_unpoisoned(&shared.queue)
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debounce_replaces_by_user_and_never_exceeds_first_mutation_plus_two_seconds() {
        let mut queue = QueueState::default();
        assert_eq!(queue.snapshot_deadline(0, 0, 1_300), 1_300);
        assert_eq!(queue.snapshot_deadline(0, 600, 1_300), 1_900);
        assert_eq!(queue.snapshot_deadline(0, 1_500, 1_300), 2_000);
        assert_eq!(queue.snapshot_deadline(0, 2_100, 1_300), 2_100);
        assert_eq!(queue.initial_mutations.len(), 1);
    }
}
