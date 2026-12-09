// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
struct TestHandler {
    tasks: Mutex<VecDeque<Box<dyn FnOnce() + Send>>>,
}

impl BackupHandler for TestHandler {
    fn post(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        lock(&self.tasks).push_back(task);
        Ok(())
    }
}

impl TestHandler {
    fn run_one(&self) -> bool {
        let task = lock(&self.tasks).pop_front();
        if let Some(task) = task {
            task();
            true
        } else {
            false
        }
    }

    fn drain(&self) {
        while self.run_one() {}
    }
}

struct TestRegistration {
    drops: Arc<AtomicUsize>,
}

impl BackupConfigSourceRegistration for TestRegistration {}

impl Drop for TestRegistration {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct SourceState {
    current: RawBackupConfigSnapshot,
    callbacks: Vec<Arc<dyn BackupConfigSourceCallback>>,
    register_failures: VecDeque<String>,
    initial_query_failure: Option<String>,
    query_failure: Option<String>,
    calls: Vec<String>,
}

#[derive(Default)]
struct TestSource {
    state: Mutex<SourceState>,
    registration_drops: Arc<AtomicUsize>,
}

impl BackupTimeoutConfigSource for TestSource {
    fn register_then_query(
        &self,
        user_id: i32,
        callback: Arc<dyn BackupConfigSourceCallback>,
    ) -> Result<BackupConfigSourceSession, String> {
        let mut state = lock(&self.state);
        state.calls.push(format!("register:{user_id}"));
        if let Some(error) = state.register_failures.pop_front() {
            return Err(error);
        }
        state.callbacks.push(callback);
        let initial = state.current.clone();
        state.calls.push(format!("query-after-register:{user_id}"));
        let initial = match state.initial_query_failure.take() {
            Some(error) => Err(error),
            None => Ok(initial),
        };
        Ok(BackupConfigSourceSession {
            registration: Arc::new(TestRegistration {
                drops: self.registration_drops.clone(),
            }),
            initial,
        })
    }

    fn query(&self, user_id: i32) -> Result<RawBackupConfigSnapshot, String> {
        let mut state = lock(&self.state);
        state.calls.push(format!("query:{user_id}"));
        if let Some(error) = state.query_failure.clone() {
            return Err(error);
        }
        Ok(state.current.clone())
    }
}

impl TestSource {
    fn set(&self, snapshot: RawBackupConfigSnapshot) {
        lock(&self.state).current = snapshot;
    }

    fn callback(&self, index: usize) -> Arc<dyn BackupConfigSourceCallback> {
        lock(&self.state).callbacks[index].clone()
    }

    fn calls(&self) -> Vec<String> {
        lock(&self.state).calls.clone()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn ready_owner(
    user_id: i32,
    source: Arc<TestSource>,
    handler: Arc<TestHandler>,
) -> Arc<NativeBackupTimeoutConfig> {
    let typed_source: Arc<dyn BackupTimeoutConfigSource> = source;
    let typed_handler: Arc<dyn BackupHandler> = handler.clone();
    let owner = NativeBackupTimeoutConfig::new(user_id, Some(typed_source), typed_handler).unwrap();
    owner.on_user_started().unwrap();
    owner.on_user_unlocked().unwrap();
    handler.drain();
    assert_eq!(owner.lifecycle(), BackupConfigLifecycle::Ready);
    owner
}

#[test]
fn successful_absent_values_publish_all_api34_defaults_only_after_unlock() {
    let source = Arc::new(TestSource::default());
    let handler = Arc::new(TestHandler::default());
    let typed_source: Arc<dyn BackupTimeoutConfigSource> = source.clone();
    let typed_handler: Arc<dyn BackupHandler> = handler.clone();
    let owner = NativeBackupTimeoutConfig::new(10, Some(typed_source), typed_handler).unwrap();

    assert_eq!(owner.snapshot(), Err(BackupConfigUnavailable::UserStopped));
    owner.on_user_started().unwrap();
    handler.drain();
    assert_eq!(owner.lifecycle(), BackupConfigLifecycle::StartedLocked);
    assert_eq!(owner.snapshot(), Err(BackupConfigUnavailable::UserLocked));

    owner.on_user_unlocked().unwrap();
    handler.drain();
    let snapshot = owner.snapshot().unwrap();
    assert_eq!(snapshot.generation(), 1);
    assert_eq!(snapshot.agent_timeouts().values, AgentTimeouts::default());
    let operation = snapshot.operation_config();
    assert_eq!(
        operation.transport_timeouts,
        BackupTransportTimeouts::default()
    );
    assert_eq!(operation.full_backup_buffers, FullBackupBuffers::default());
    assert_eq!(operation.restore_flags, RestoreFeatureFlags::default());
    assert_eq!(
        snapshot.scheduling_config().values,
        SchedulingConfig::default()
    );
    assert_eq!(
        source.calls(),
        vec!["register:10", "query-after-register:10"]
    );
}

#[test]
fn parses_every_global_and_secure_key_with_java_signed_and_boolean_semantics() {
    let source = Arc::new(TestSource::default());
    source.set(RawBackupConfigSnapshot {
        source_generation: 7,
        agent_timeout_parameters: Some(format!(
            " {KV_BACKUP_AGENT_TIMEOUT_MILLIS} = -1,{FULL_BACKUP_AGENT_TIMEOUT_MILLIS}=2,\
             {SHARED_BACKUP_AGENT_TIMEOUT_MILLIS}=3,{RESTORE_AGENT_TIMEOUT_MILLIS}=4,\
             {RESTORE_SYSTEM_AGENT_TIMEOUT_MILLIS}=5,\
             {RESTORE_AGENT_FINISHED_TIMEOUT_MILLIS}=6,\
             {RESTORE_SESSION_TIMEOUT_MILLIS}=7,{QUOTA_EXCEEDED_TIMEOUT_MILLIS}=+8"
        )),
        manager_constants: Some(format!(
            "{KEY_VALUE_BACKUP_INTERVAL_MILLISECONDS}=-9,\
             {KEY_VALUE_BACKUP_FUZZ_MILLISECONDS}=10,\
             {KEY_VALUE_BACKUP_REQUIRE_CHARGING}=TRUE,\
             {KEY_VALUE_BACKUP_REQUIRED_NETWORK_TYPE}=-11,\
             {FULL_BACKUP_INTERVAL_MILLISECONDS}=12,\
             {FULL_BACKUP_REQUIRE_CHARGING}=not-a-boolean,\
             {FULL_BACKUP_REQUIRED_NETWORK_TYPE}=13,\
             {BACKUP_FINISHED_NOTIFICATION_RECEIVERS}=:one::two:"
        )),
        device_config: BTreeMap::new(),
    });
    let handler = Arc::new(TestHandler::default());
    let owner = ready_owner(0, source, handler);
    let snapshot = owner.snapshot().unwrap();
    let agent = snapshot.agent_timeouts().values;
    assert_eq!(
        agent,
        AgentTimeouts {
            kv_backup_agent_timeout_millis: -1,
            full_backup_agent_timeout_millis: 2,
            shared_backup_agent_timeout_millis: 3,
            restore_agent_timeout_millis: 4,
            restore_system_agent_timeout_millis: 5,
            restore_agent_finished_timeout_millis: 6,
            restore_session_timeout_millis: 7,
            quota_exceeded_timeout_millis: 8,
        }
    );
    let scheduling = snapshot.scheduling_config().values;
    assert_eq!(scheduling.key_value_backup_interval_milliseconds, -9);
    assert_eq!(scheduling.key_value_backup_fuzz_milliseconds, 10);
    assert!(scheduling.key_value_backup_require_charging);
    assert_eq!(scheduling.key_value_backup_required_network_type, -11);
    assert_eq!(scheduling.full_backup_interval_milliseconds, 12);
    assert!(!scheduling.full_backup_require_charging);
    assert_eq!(scheduling.full_backup_required_network_type, 13);
    assert_eq!(
        scheduling.backup_finished_notification_receivers,
        vec!["", "one", "", "two"]
    );
    assert_eq!(scheduling.busy_backoff_min_millis, 3_600_000);
    assert_eq!(scheduling.busy_backoff_fuzz_millis, 7_200_000);
    assert!(scheduling.full_backup_requires_device_idle);
}

#[test]
fn malformed_whole_list_and_invalid_numeric_value_use_exact_defaults() {
    let source = Arc::new(TestSource::default());
    source.set(RawBackupConfigSnapshot {
        source_generation: 1,
        agent_timeout_parameters: Some(format!("{KV_BACKUP_AGENT_TIMEOUT_MILLIS}=99,malformed")),
        manager_constants: Some(format!(
            "{KEY_VALUE_BACKUP_INTERVAL_MILLISECONDS}=bad,\
             {FULL_BACKUP_INTERVAL_MILLISECONDS}=123,\
             {FULL_BACKUP_REQUIRED_NETWORK_TYPE}=2147483648"
        )),
        device_config: BTreeMap::new(),
    });
    let owner = ready_owner(0, source, Arc::new(TestHandler::default()));
    assert_eq!(
        owner.snapshot().unwrap().agent_timeouts().values,
        AgentTimeouts::default()
    );
    let schedule = owner.snapshot().unwrap().scheduling_config().values;
    assert_eq!(
        schedule.key_value_backup_interval_milliseconds,
        DEFAULT_KEY_VALUE_BACKUP_INTERVAL_MILLISECONDS
    );
    assert_eq!(schedule.full_backup_interval_milliseconds, 123);
    assert_eq!(
        schedule.full_backup_required_network_type,
        DEFAULT_FULL_BACKUP_REQUIRED_NETWORK_TYPE
    );
}

#[test]
fn device_config_has_its_five_api34_keys_and_typed_invalid_fallback() {
    let source = Arc::new(TestSource::default());
    let mut device_config = BTreeMap::new();
    device_config.insert(
        BACKUP_TRANSPORT_FUTURE_TIMEOUT_MILLIS.to_owned(),
        Some("-1".to_owned()),
    );
    device_config.insert(
        BACKUP_TRANSPORT_CALLBACK_TIMEOUT_MILLIS.to_owned(),
        Some("bad".to_owned()),
    );
    device_config.insert(
        FULL_BACKUP_WRITE_TO_TRANSPORT_BUFFER_SIZE_BYTES.to_owned(),
        Some("-3".to_owned()),
    );
    device_config.insert(FULL_BACKUP_UTILS_ROUTE_BUFFER_SIZE_BYTES.to_owned(), None);
    device_config.insert(
        UNIFIED_RESTORE_CONTINUE_AFTER_TRANSPORT_FAILURE_IN_KV_RESTORE.to_owned(),
        Some("anything".to_owned()),
    );
    source.set(RawBackupConfigSnapshot {
        source_generation: 4,
        device_config,
        ..RawBackupConfigSnapshot::default()
    });
    let owner = ready_owner(0, source, Arc::new(TestHandler::default()));
    let operation = owner.backup_operation_config().unwrap();
    assert_eq!(operation.transport_timeouts.future_timeout_millis, -1);
    assert_eq!(
        operation.transport_timeouts.callback_timeout_millis,
        DEFAULT_BACKUP_TRANSPORT_CALLBACK_TIMEOUT_MILLIS
    );
    assert_eq!(
        operation
            .full_backup_buffers
            .write_to_transport_buffer_size_bytes,
        -3
    );
    assert_eq!(
        operation.full_backup_buffers.utils_route_buffer_size_bytes,
        DEFAULT_FULL_BACKUP_UTILS_ROUTE_BUFFER_SIZE_BYTES
    );
    assert!(
        !operation
            .restore_flags
            .continue_after_transport_failure_in_kv_restore
    );
}

#[test]
fn settingsprovider_materialized_resource_overlay_strings_are_effective_values() {
    let source = Arc::new(TestSource::default());
    source.set(RawBackupConfigSnapshot {
        source_generation: 1,
        agent_timeout_parameters: Some(format!("{KV_BACKUP_AGENT_TIMEOUT_MILLIS}=111")),
        manager_constants: Some(format!("{FULL_BACKUP_INTERVAL_MILLISECONDS}=222")),
        device_config: BTreeMap::new(),
    });
    let owner = ready_owner(12, source, Arc::new(TestHandler::default()));
    let snapshot = owner.snapshot().unwrap();
    assert_eq!(
        snapshot
            .agent_timeouts()
            .values
            .kv_backup_agent_timeout_millis,
        111
    );
    assert_eq!(
        snapshot
            .scheduling_config()
            .values
            .full_backup_interval_milliseconds,
        222
    );
    // Missing keys within an overlay string still use Backup's hard-coded defaults.
    assert_eq!(
        snapshot
            .agent_timeouts()
            .values
            .full_backup_agent_timeout_millis,
        DEFAULT_FULL_BACKUP_AGENT_TIMEOUT_MILLIS
    );
}

#[test]
fn one_change_publishes_one_atomic_generation_to_every_consumer_projection() {
    let source = Arc::new(TestSource::default());
    source.set(RawBackupConfigSnapshot {
        source_generation: 1,
        ..RawBackupConfigSnapshot::default()
    });
    let handler = Arc::new(TestHandler::default());
    let owner = ready_owner(0, source.clone(), handler.clone());
    let first = owner.snapshot().unwrap();

    source.set(RawBackupConfigSnapshot {
        source_generation: 2,
        agent_timeout_parameters: Some(format!("{KV_BACKUP_AGENT_TIMEOUT_MILLIS}=17")),
        manager_constants: Some(format!("{FULL_BACKUP_INTERVAL_MILLISECONDS}=18")),
        device_config: BTreeMap::from([(
            BACKUP_TRANSPORT_FUTURE_TIMEOUT_MILLIS.to_owned(),
            Some("19".to_owned()),
        )]),
    });
    source
        .callback(0)
        .on_source_event(BackupConfigSourceEvent::Changed {
            source_generation: 2,
        });
    // Callback delivery cannot update on its Binder/Settings executor.
    assert_eq!(owner.snapshot().unwrap(), first);
    handler.drain();

    let second = owner.snapshot().unwrap();
    assert_eq!(second.generation(), first.generation() + 1);
    assert_eq!(second.agent_timeouts().generation, second.generation());
    assert_eq!(second.operation_config().generation, second.generation());
    assert_eq!(second.scheduling_config().generation, second.generation());
    assert_eq!(second.transport_timeouts().generation, second.generation());
    assert_eq!(
        second
            .agent_timeouts()
            .values
            .kv_backup_agent_timeout_millis,
        17
    );
    assert_eq!(
        second
            .scheduling_config()
            .values
            .full_backup_interval_milliseconds,
        18
    );
    assert_eq!(second.transport_timeouts().values.future_timeout_millis, 19);

    // Duplicate/stale notifications cannot create a generation or restore older data.
    source
        .callback(0)
        .on_source_event(BackupConfigSourceEvent::Changed {
            source_generation: 1,
        });
    handler.drain();
    assert_eq!(owner.snapshot().unwrap(), second);
}

#[test]
fn provider_death_fails_closed_and_reconnect_registers_before_query() {
    let source = Arc::new(TestSource::default());
    source.set(RawBackupConfigSnapshot {
        source_generation: 9,
        ..RawBackupConfigSnapshot::default()
    });
    let handler = Arc::new(TestHandler::default());
    let owner = ready_owner(11, source.clone(), handler.clone());
    let old_callback = source.callback(0);
    old_callback.on_source_event(BackupConfigSourceEvent::ProviderDied);
    handler.drain();
    assert_eq!(owner.lifecycle(), BackupConfigLifecycle::WaitingForProvider);
    assert!(matches!(
        owner.snapshot(),
        Err(BackupConfigUnavailable::ProviderUnavailable(_))
    ));

    // Source generations may restart at zero with the replacement provider.
    source.set(RawBackupConfigSnapshot {
        source_generation: 0,
        agent_timeout_parameters: Some(format!("{KV_BACKUP_AGENT_TIMEOUT_MILLIS}=71")),
        ..RawBackupConfigSnapshot::default()
    });
    old_callback.on_source_event(BackupConfigSourceEvent::ProviderAvailable);
    handler.drain();
    assert_eq!(owner.lifecycle(), BackupConfigLifecycle::Ready);
    assert_eq!(owner.snapshot().unwrap().generation(), 2);
    assert_eq!(
        owner
            .snapshot()
            .unwrap()
            .agent_timeouts()
            .values
            .kv_backup_agent_timeout_millis,
        71
    );
    assert_eq!(
        source.calls(),
        vec![
            "register:11",
            "query-after-register:11",
            "register:11",
            "query-after-register:11"
        ]
    );
    assert_eq!(source.registration_drops.load(Ordering::SeqCst), 1);

    // The replaced registration cannot mutate the new binding.
    source.set(RawBackupConfigSnapshot {
        source_generation: 100,
        agent_timeout_parameters: Some(format!("{KV_BACKUP_AGENT_TIMEOUT_MILLIS}=999")),
        ..RawBackupConfigSnapshot::default()
    });
    old_callback.on_source_event(BackupConfigSourceEvent::Changed {
        source_generation: 100,
    });
    handler.drain();
    assert_eq!(
        owner
            .snapshot()
            .unwrap()
            .agent_timeouts()
            .values
            .kv_backup_agent_timeout_millis,
        71
    );
}

#[test]
fn user_stop_drops_registration_and_rejects_late_observer_delivery() {
    let source = Arc::new(TestSource::default());
    source.set(RawBackupConfigSnapshot {
        source_generation: 1,
        ..RawBackupConfigSnapshot::default()
    });
    let handler = Arc::new(TestHandler::default());
    let owner = ready_owner(0, source.clone(), handler.clone());
    let callback = source.callback(0);

    owner.on_user_stopped().unwrap();
    handler.drain();
    assert_eq!(owner.lifecycle(), BackupConfigLifecycle::Stopped);
    assert_eq!(owner.snapshot(), Err(BackupConfigUnavailable::UserStopped));
    assert_eq!(source.registration_drops.load(Ordering::SeqCst), 1);

    source.set(RawBackupConfigSnapshot {
        source_generation: 2,
        agent_timeout_parameters: Some(format!("{KV_BACKUP_AGENT_TIMEOUT_MILLIS}=42")),
        ..RawBackupConfigSnapshot::default()
    });
    callback.on_source_event(BackupConfigSourceEvent::Changed {
        source_generation: 2,
    });
    handler.drain();
    assert_eq!(owner.snapshot(), Err(BackupConfigUnavailable::UserStopped));
}

#[test]
fn duplicate_user_start_does_not_revoke_a_ready_snapshot() {
    let source = Arc::new(TestSource::default());
    source.set(RawBackupConfigSnapshot {
        source_generation: 1,
        ..RawBackupConfigSnapshot::default()
    });
    let handler = Arc::new(TestHandler::default());
    let owner = ready_owner(0, source.clone(), handler.clone());
    let before = owner.snapshot().unwrap();
    owner.on_user_started().unwrap();
    handler.drain();
    assert_eq!(owner.lifecycle(), BackupConfigLifecycle::Ready);
    assert_eq!(owner.snapshot().unwrap(), before);
    assert_eq!(source.calls().len(), 2);
}

#[test]
fn no_source_never_turns_defaults_into_false_readiness() {
    let handler = Arc::new(TestHandler::default());
    let typed_handler: Arc<dyn BackupHandler> = handler.clone();
    let owner = NativeBackupTimeoutConfig::new(0, None, typed_handler).unwrap();
    owner.on_user_started().unwrap();
    owner.on_user_unlocked().unwrap();
    handler.drain();
    assert_eq!(owner.lifecycle(), BackupConfigLifecycle::WaitingForProvider);
    assert_eq!(
        owner.snapshot(),
        Err(BackupConfigUnavailable::MissingSource)
    );
}

#[test]
fn failed_initial_connect_and_failed_refresh_remain_fail_closed_until_retry() {
    let source = Arc::new(TestSource::default());
    lock(&source.state)
        .register_failures
        .push_back("not published".to_owned());
    let handler = Arc::new(TestHandler::default());
    let typed_source: Arc<dyn BackupTimeoutConfigSource> = source.clone();
    let typed_handler: Arc<dyn BackupHandler> = handler.clone();
    let owner = NativeBackupTimeoutConfig::new(3, Some(typed_source), typed_handler).unwrap();
    owner.on_user_started().unwrap();
    owner.on_user_unlocked().unwrap();
    handler.drain();
    assert!(owner.snapshot().is_err());

    source.set(RawBackupConfigSnapshot {
        source_generation: 1,
        ..RawBackupConfigSnapshot::default()
    });
    owner.on_settings_provider_available().unwrap();
    handler.drain();
    assert!(owner.snapshot().is_ok());

    lock(&source.state).query_failure = Some("dead transaction".to_owned());
    source
        .callback(0)
        .on_source_event(BackupConfigSourceEvent::Changed {
            source_generation: 2,
        });
    handler.drain();
    assert!(matches!(
        owner.snapshot(),
        Err(BackupConfigUnavailable::ProviderUnavailable(_))
    ));

    lock(&source.state).query_failure = None;
    source.set(RawBackupConfigSnapshot {
        source_generation: 3,
        agent_timeout_parameters: Some(format!("{KV_BACKUP_AGENT_TIMEOUT_MILLIS}=313")),
        ..RawBackupConfigSnapshot::default()
    });
    source
        .callback(0)
        .on_source_event(BackupConfigSourceEvent::Changed {
            source_generation: 3,
        });
    handler.drain();
    assert_eq!(owner.lifecycle(), BackupConfigLifecycle::Ready);
    assert_eq!(
        owner
            .snapshot()
            .unwrap()
            .agent_timeouts()
            .values
            .kv_backup_agent_timeout_millis,
        313
    );
}

#[test]
fn failed_initial_query_retains_registration_for_connection_recovery() {
    let source = Arc::new(TestSource::default());
    lock(&source.state).initial_query_failure = Some("initial dead object".to_owned());
    let handler = Arc::new(TestHandler::default());
    let typed_source: Arc<dyn BackupTimeoutConfigSource> = source.clone();
    let typed_handler: Arc<dyn BackupHandler> = handler.clone();
    let owner = NativeBackupTimeoutConfig::new(4, Some(typed_source), typed_handler).unwrap();
    owner.on_user_started().unwrap();
    owner.on_user_unlocked().unwrap();
    handler.drain();
    assert_eq!(owner.lifecycle(), BackupConfigLifecycle::WaitingForProvider);
    assert_eq!(source.registration_drops.load(Ordering::SeqCst), 0);

    source.set(RawBackupConfigSnapshot {
        source_generation: 0,
        ..RawBackupConfigSnapshot::default()
    });
    source
        .callback(0)
        .on_source_event(BackupConfigSourceEvent::ProviderAvailable);
    handler.drain();
    assert_eq!(owner.lifecycle(), BackupConfigLifecycle::Ready);
    assert_eq!(source.registration_drops.load(Ordering::SeqCst), 1);
}

#[test]
fn restore_timeout_uses_app_id_for_secondary_users_and_negative_uid_is_not_core() {
    let values = AgentTimeouts {
        restore_agent_timeout_millis: 10,
        restore_system_agent_timeout_millis: 20,
        ..AgentTimeouts::default()
    };
    assert_eq!(values.restore_agent_timeout_for_uid(9999), 20);
    assert_eq!(values.restore_agent_timeout_for_uid(10_000), 10);
    assert_eq!(values.restore_agent_timeout_for_uid(1_000_999), 20);
    assert_eq!(values.restore_agent_timeout_for_uid(1_010_000), 10);
    assert_eq!(values.restore_agent_timeout_for_uid(-1), 10);
}

#[test]
fn invalid_user_is_rejected_at_construction() {
    let handler: Arc<dyn BackupHandler> = Arc::new(TestHandler::default());
    assert!(matches!(
        NativeBackupTimeoutConfig::new(-1, None, handler),
        Err(BackupConfigUnavailable::InvalidUser(-1))
    ));
}
