// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct FakeClock(u64);

impl UptimeClock for FakeClock {
    fn uptime_millis(&self) -> Result<u64, OperationError> {
        Ok(self.0)
    }
}

struct SequenceRandom {
    values: Mutex<VecDeque<u32>>,
}

impl SequenceRandom {
    fn new(values: Vec<u32>) -> Self {
        Self {
            values: Mutex::new(values.into()),
        }
    }
}

impl TokenRandom for SequenceRandom {
    fn next_u32(&self) -> Result<u32, OperationError> {
        Ok(lock_unpoisoned(&self.values).pop_front().unwrap_or(0x1200))
    }
}

#[derive(Default)]
struct FakeHandler {
    current: AtomicBool,
    reject_schedule: AtomicBool,
    scheduled: Mutex<Vec<(u64, TimeoutMessage)>>,
    removed: Mutex<Vec<TimeoutMessage>>,
    posts: AtomicUsize,
}

impl BackupHandler for FakeHandler {
    fn schedule_timeout(
        &self,
        deadline_uptime_millis: u64,
        message: TimeoutMessage,
    ) -> Result<(), OperationError> {
        if self.reject_schedule.load(Ordering::SeqCst) {
            return Err(OperationError::Handler("schedule rejected".to_owned()));
        }
        lock_unpoisoned(&self.scheduled).push((deadline_uptime_millis, message));
        Ok(())
    }

    fn remove_timeout(&self, message: TimeoutMessage) -> Result<(), OperationError> {
        lock_unpoisoned(&self.removed).push(message);
        lock_unpoisoned(&self.scheduled).retain(|(_, item)| *item != message);
        Ok(())
    }

    fn post(&self, task: Box<dyn FnOnce() + Send + 'static>) -> Result<(), OperationError> {
        self.posts.fetch_add(1, Ordering::SeqCst);
        task();
        Ok(())
    }

    fn is_current_thread(&self) -> Result<bool, OperationError> {
        Ok(self.current.load(Ordering::SeqCst))
    }
}

struct FakeIdentity {
    expected: ExpectedAgentIdentity,
    calling: Mutex<CallingIdentity>,
    current: AtomicBool,
    cleared: AtomicUsize,
}

#[derive(Default)]
struct FakeWaitThreads {
    binder: AtomicBool,
}

impl BlockingWaitThreadPolicy for FakeWaitThreads {
    fn is_binder_thread(&self) -> Result<bool, OperationError> {
        Ok(self.binder.load(Ordering::SeqCst))
    }
}

impl FakeIdentity {
    fn new() -> Self {
        Self {
            expected: ExpectedAgentIdentity {
                uid: 10_123,
                pid: 42,
                process_start_sequence: 7,
            },
            calling: Mutex::new(CallingIdentity {
                uid: 10_123,
                pid: 42,
            }),
            current: AtomicBool::new(true),
            cleared: AtomicUsize::new(0),
        }
    }
}

impl AgentIdentityAuthority for FakeIdentity {
    fn resolve_expected_agent(
        &self,
        _user_id: i32,
        _package_name: &str,
        _connection_generation: u64,
    ) -> Result<ExpectedAgentIdentity, OperationError> {
        Ok(self.expected.clone())
    }

    fn calling_identity(&self) -> Result<CallingIdentity, OperationError> {
        Ok(*lock_unpoisoned(&self.calling))
    }

    fn is_expected_agent_current(
        &self,
        _user_id: i32,
        _package_name: &str,
        _connection_generation: u64,
        expected: &ExpectedAgentIdentity,
    ) -> Result<bool, OperationError> {
        Ok(self.current.load(Ordering::SeqCst) && expected == &self.expected)
    }

    fn with_cleared_calling_identity(
        &self,
        call: &mut dyn FnMut() -> Result<(), OperationError>,
    ) -> Result<(), OperationError> {
        self.cleared.fetch_add(1, Ordering::SeqCst);
        call()
    }
}

fn storage_with_random(
    values: Vec<u32>,
) -> (
    OperationStorage,
    Arc<FakeHandler>,
    Arc<FakeIdentity>,
    Arc<FakeWaitThreads>,
) {
    let handler = Arc::new(FakeHandler::default());
    let identity = Arc::new(FakeIdentity::new());
    let wait_threads = Arc::new(FakeWaitThreads::default());
    let storage = OperationStorage::new(
        10,
        OperationStorageDependencies {
            clock: Arc::new(FakeClock(1_000)),
            random: Arc::new(SequenceRandom::new(values)),
            handler: handler.clone(),
            wait_threads: wait_threads.clone(),
            agent_identity: identity.clone(),
        },
    )
    .unwrap();
    (storage, handler, identity, wait_threads)
}

fn task_spec(
    owner_operation_id: u64,
    operation_type: OperationType,
    package_names: Vec<&str>,
    cleanup: CleanupPolicy,
) -> OperationSpec {
    OperationSpec {
        owner_operation_id,
        initial_state: OperationState::Pending,
        operation_type,
        package_names: package_names.into_iter().map(str::to_owned).collect(),
        connection_generation: None,
        timeout_millis: if operation_type.has_timeout() {
            Some(500)
        } else {
            None
        },
        cleanup,
    }
}

fn agent_spec(owner_operation_id: u64, package_name: &str, generation: u64) -> AgentOperationSpec {
    AgentOperationSpec {
        owner_operation_id,
        package_name: package_name.to_owned(),
        connection_generation: generation,
        operation_type: OperationType::RestoreWait,
        timeout_millis: 500,
    }
}

#[test]
fn token_allocation_is_nonzero_and_recovers_from_low_byte_wrap_collision() {
    let mut random = vec![0; 256];
    random.push(0x100);
    let (storage, _, _, _) = storage_with_random(random);
    let mut leases = Vec::new();
    for owner in 1..=256 {
        leases.push(
            storage
                .register_task(
                    task_spec(
                        owner,
                        OperationType::Backup,
                        vec![],
                        CleanupPolicy::StorageRemoves,
                    ),
                    None,
                )
                .unwrap(),
        );
    }
    let tokens: BTreeSet<i32> = leases.iter().map(OperationLease::wire_token).collect();
    assert_eq!(tokens.len(), 256);
    assert!(!tokens.contains(&0));
    assert!(tokens.contains(&0x101));
}

#[test]
fn reused_wire_token_rejects_stale_generation() {
    let (storage, _, _, _) = storage_with_random(vec![0; 300]);
    let first = storage
        .register_task(
            task_spec(
                1,
                OperationType::Backup,
                vec![],
                CleanupPolicy::StorageRemoves,
            ),
            None,
        )
        .unwrap();
    let stale_key = first.key();
    assert!(storage.remove_operation(first.wire_token()).unwrap());

    for owner in 2..=255 {
        let lease = storage
            .register_task(
                task_spec(
                    owner,
                    OperationType::Backup,
                    vec![],
                    CleanupPolicy::StorageRemoves,
                ),
                None,
            )
            .unwrap();
        assert!(storage.remove_operation(lease.wire_token()).unwrap());
    }
    let current = storage
        .register_task(
            task_spec(
                256,
                OperationType::Backup,
                vec![],
                CleanupPolicy::StorageRemoves,
            ),
            None,
        )
        .unwrap();
    assert_eq!(current.wire_token(), stale_key.token);
    assert_ne!(current.operation_generation(), stale_key.generation);
    assert!(!storage.remove_operation_exact(stale_key).unwrap());
    assert!(!storage.on_operation_complete(stale_key, 1).unwrap());
    assert!(storage.is_pending_exact(current.key()));
}

#[test]
fn package_reverse_index_and_remove_are_exact() {
    let (storage, _, _, _) = storage_with_random(vec![0x1000, 0x2000]);
    let first = storage
        .register_task(
            task_spec(
                1,
                OperationType::Backup,
                vec!["pkg.a", "pkg.b", "pkg.b"],
                CleanupPolicy::CallbackRemoves,
            ),
            Some(Arc::new(TestTask)),
        )
        .unwrap();
    let second = storage
        .register_task(
            task_spec(
                2,
                OperationType::Backup,
                vec!["pkg.b", "pkg.c"],
                CleanupPolicy::CallbackRemoves,
            ),
            Some(Arc::new(TestTask)),
        )
        .unwrap();
    assert_eq!(
        storage.operation_tokens_for_package("pkg.b"),
        [first.wire_token(), second.wire_token()]
            .into_iter()
            .collect()
    );
    assert!(storage.remove_operation(second.wire_token()).unwrap());
    assert_eq!(
        storage.operation_tokens_for_package("pkg.b"),
        [first.wire_token()].into_iter().collect()
    );
    assert!(storage.operation_tokens_for_package("pkg.c").is_empty());
}

#[test]
fn registration_preserves_api34_initial_terminal_states_without_scheduling_timeout() {
    let (storage, handler, _, _) = storage_with_random(vec![0x1000, 0x2000]);
    let mut acknowledged = task_spec(
        1,
        OperationType::RestoreWait,
        vec!["pkg.a"],
        CleanupPolicy::WaiterRemoves,
    );
    acknowledged.initial_state = OperationState::Acknowledged;
    let acknowledged = storage.register_task(acknowledged, None).unwrap();

    let mut cancelled = task_spec(
        2,
        OperationType::BackupWait,
        vec!["pkg.b"],
        CleanupPolicy::WaiterRemoves,
    );
    cancelled.initial_state = OperationState::Cancelled;
    let cancelled = storage.register_task(cancelled, None).unwrap();

    assert_eq!(
        storage.operation_tokens_for_state(OperationState::Acknowledged),
        [acknowledged.wire_token()].into_iter().collect()
    );
    assert_eq!(
        storage.operation_tokens_for_state(OperationState::Cancelled),
        [cancelled.wire_token()].into_iter().collect()
    );
    assert!(lock_unpoisoned(&handler.scheduled).is_empty());
    assert_eq!(
        acknowledged.wait().unwrap().cause,
        TerminalCause::AgentAcknowledged
    );
    assert_eq!(cancelled.wait().unwrap().cause, TerminalCause::Cancelled);
}

struct TestTask;

impl BackupRestoreTask for TestTask {
    fn operation_complete(&self, _result: i64) {}
    fn handle_cancel(&self, _cancel_all: bool) {}
}

#[test]
fn duplicate_and_late_ack_are_rejected_with_one_terminal_callback() {
    let (storage, handler, _, _) = storage_with_random(vec![0x1000]);
    let reports = Arc::new(Mutex::new(Vec::new()));
    let reports_for_callback = reports.clone();
    let lease = storage
        .begin_agent_async(
            agent_spec(1, "pkg.a", 1),
            Box::new(move |report| lock_unpoisoned(&reports_for_callback).push(report)),
        )
        .unwrap();
    assert!(storage.on_operation_complete(lease.key(), 99).unwrap());
    assert!(!storage.on_operation_complete(lease.key(), 100).unwrap());
    assert!(!lease.cancel(TerminalCause::TimedOut, false).unwrap());
    assert_eq!(handler.posts.load(Ordering::SeqCst), 1);
    let reports = lock_unpoisoned(&reports);
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].cause, TerminalCause::AgentAcknowledged);
    assert_eq!(reports[0].result, 99);
    assert_eq!(storage.num_operations(), 0);
}

struct ReentrantTask {
    storage: OperationStorage,
    callbacks: Arc<Mutex<Vec<(usize, bool)>>>,
}

impl BackupRestoreTask for ReentrantTask {
    fn operation_complete(&self, _result: i64) {
        lock_unpoisoned(&self.callbacks).push((self.storage.num_operations(), false));
    }

    fn handle_cancel(&self, cancel_all: bool) {
        lock_unpoisoned(&self.callbacks).push((self.storage.num_operations(), cancel_all));
    }
}

#[test]
fn cancellation_callback_runs_after_unlock_and_sees_published_state() {
    let (storage, _, _, _) = storage_with_random(vec![0x1000]);
    let callbacks = Arc::new(Mutex::new(Vec::new()));
    let task = Arc::new(ReentrantTask {
        storage: storage.clone(),
        callbacks: callbacks.clone(),
    });
    let lease = storage
        .register_task(
            task_spec(
                1,
                OperationType::BackupWait,
                vec!["pkg.a"],
                CleanupPolicy::StorageRemoves,
            ),
            Some(task),
        )
        .unwrap();
    assert!(lease.cancel(TerminalCause::TimedOut, false).unwrap());
    assert_eq!(*lock_unpoisoned(&callbacks), vec![(0, false)]);
}

#[test]
fn blocking_wait_wakes_on_ack_and_consumes_terminal_once() {
    let (storage, _, _, _) = storage_with_random(vec![0x1000]);
    let lease = storage
        .begin_agent_blocking(agent_spec(1, "pkg.a", 1))
        .unwrap();
    let waiter = lease.clone();
    let thread = std::thread::spawn(move || waiter.wait().unwrap());
    assert!(storage.on_operation_complete(lease.key(), 7).unwrap());
    let report = thread.join().unwrap();
    assert_eq!(report.cause, TerminalCause::AgentAcknowledged);
    assert_eq!(report.result, 7);
    assert_eq!(
        lease.wait(),
        Err(OperationError::WaitAlreadyConsumed(lease.key()))
    );
}

#[test]
fn blocking_wait_on_backup_handler_fails_without_waiting() {
    let (storage, handler, _, _) = storage_with_random(vec![0x1000]);
    let lease = storage
        .begin_agent_blocking(agent_spec(1, "pkg.a", 1))
        .unwrap();
    handler.current.store(true, Ordering::SeqCst);
    assert_eq!(
        lease.wait(),
        Err(OperationError::BlockingWaitOnBackupHandler)
    );
}

#[test]
fn blocking_wait_on_binder_pool_fails_without_waiting() {
    let (storage, _, _, wait_threads) = storage_with_random(vec![0x1000]);
    let lease = storage
        .begin_agent_blocking(agent_spec(1, "pkg.a", 1))
        .unwrap();
    wait_threads.binder.store(true, Ordering::SeqCst);
    assert_eq!(
        lease.wait(),
        Err(OperationError::BlockingWaitOnBinderThread)
    );
}

#[test]
fn typed_timeout_requires_handler_thread_and_only_matches_exact_generation() {
    let (storage, handler, _, _) = storage_with_random(vec![0x1000]);
    let lease = storage
        .begin_agent_blocking(agent_spec(1, "pkg.a", 1))
        .unwrap();
    let message = TimeoutMessage {
        user_id: 10,
        key: lease.key(),
        operation_type: OperationType::RestoreWait,
    };
    assert_eq!(
        storage.handle_timeout(message),
        Err(OperationError::WrongTimeoutThread)
    );
    handler.current.store(true, Ordering::SeqCst);
    let stale = TimeoutMessage {
        key: OperationKey {
            token: lease.wire_token(),
            generation: lease.operation_generation() + 1,
        },
        ..message
    };
    assert!(!storage.handle_timeout(stale).unwrap());
    assert!(storage.handle_timeout(message).unwrap());
    handler.current.store(false, Ordering::SeqCst);
    assert_eq!(lease.wait().unwrap().cause, TerminalCause::TimedOut);
}

#[test]
fn package_death_cancels_only_the_matching_connection_generation() {
    let (storage, _, _, _) = storage_with_random(vec![0x1000, 0x2000]);
    let first = storage
        .begin_agent_blocking(agent_spec(1, "pkg.a", 7))
        .unwrap();
    let second = storage
        .begin_agent_blocking(agent_spec(2, "pkg.a", 8))
        .unwrap();
    assert_eq!(
        storage
            .cancel_package_operations("pkg.a", Some(7), TerminalCause::ProcessDied,)
            .unwrap(),
        1
    );
    assert_eq!(first.wait().unwrap().cause, TerminalCause::ProcessDied);
    assert!(storage.is_pending_exact(second.key()));
}

#[test]
fn user_stop_drains_indexes_rejects_new_work_and_preserves_waiter_terminal() {
    let (storage, _, _, _) = storage_with_random(vec![0x1000, 0x2000]);
    let lease = storage
        .begin_agent_blocking(agent_spec(1, "pkg.a", 1))
        .unwrap();
    assert_eq!(storage.stop_user().unwrap(), 1);
    assert_eq!(storage.num_operations(), 0);
    assert!(storage.operation_tokens_for_package("pkg.a").is_empty());
    assert_eq!(lease.wait().unwrap().cause, TerminalCause::UserStopped);
    assert!(matches!(
        storage.begin_agent_blocking(agent_spec(2, "pkg.b", 2)),
        Err(OperationError::OwnerStopped)
    ));
    assert_eq!(storage.stop_user().unwrap(), 0);
}

#[test]
fn agent_ack_validates_identity_before_clear_and_rejects_stale_process() {
    let (storage, _, identity, _) = storage_with_random(vec![0x1000, 0x2000]);
    let lease = storage
        .begin_agent_async(agent_spec(1, "pkg.a", 1), Box::new(|_| {}))
        .unwrap();
    *lock_unpoisoned(&identity.calling) = CallingIdentity {
        uid: 10_124,
        pid: 42,
    };
    assert_eq!(
        lease.operation_complete_from_agent(
            10,
            lease.wire_token(),
            lease.operation_generation(),
            0
        ),
        Err(OperationError::AgentIdentityMismatch)
    );
    assert_eq!(identity.cleared.load(Ordering::SeqCst), 0);

    *lock_unpoisoned(&identity.calling) = CallingIdentity {
        uid: 10_123,
        pid: 42,
    };
    identity.current.store(false, Ordering::SeqCst);
    assert_eq!(
        lease.operation_complete_from_agent(
            10,
            lease.wire_token(),
            lease.operation_generation(),
            0
        ),
        Err(OperationError::AgentIdentityMismatch)
    );
    identity.current.store(true, Ordering::SeqCst);
    assert!(lease
        .operation_complete_from_agent(10, lease.wire_token(), lease.operation_generation(), 0)
        .unwrap());
    assert_eq!(identity.cleared.load(Ordering::SeqCst), 1);
    assert!(!lease
        .operation_complete_from_agent(10, lease.wire_token(), lease.operation_generation(), 1)
        .unwrap());
    assert_eq!(identity.cleared.load(Ordering::SeqCst), 1);
}

#[test]
fn timeout_schedule_failure_rolls_back_all_indexes() {
    let (storage, handler, _, _) = storage_with_random(vec![0x1000]);
    handler.reject_schedule.store(true, Ordering::SeqCst);
    assert!(matches!(
        storage.begin_agent_blocking(agent_spec(1, "pkg.a", 1)),
        Err(OperationError::Handler(_))
    ));
    assert_eq!(storage.num_operations(), 0);
    assert!(storage.operation_tokens_for_package("pkg.a").is_empty());
}
