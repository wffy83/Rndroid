// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/infra/ServiceConnector.java
// Copyright (C) 2019 The Android Open Source Project

//! Exercises the normal ServiceConnector API with live main and job Loopers.

use super::native_service_connector::*;
use native_handler_runtime::{CallbackFailure, Executor, Handler, Looper, current_thread_tid};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

trait Remote: Send + Sync {
    fn value(&self) -> i32;
}

struct RemoteImpl(i32);

impl Remote for RemoteImpl {
    fn value(&self) -> i32 {
        self.0
    }
}

#[derive(Default)]
struct TestBinderState {
    recipient: Option<Arc<dyn BinderDeathRecipient>>,
}

#[derive(Default)]
struct TestBinder {
    state: Mutex<TestBinderState>,
}

impl TestBinder {
    fn die(&self) {
        let recipient = self.state.lock().unwrap().recipient.clone();
        if let Some(recipient) = recipient {
            recipient.binder_died();
        }
    }
}

impl ServiceBinder for TestBinder {
    fn link_to_death(
        &self,
        recipient: Arc<dyn BinderDeathRecipient>,
    ) -> Result<Option<Box<dyn BinderDeathRegistration>>, String> {
        self.state.lock().unwrap().recipient = Some(recipient);
        Ok(None)
    }
}

#[derive(Default)]
struct TestBindingState {
    binds: Vec<u32>,
    unbinds: usize,
    executor: Option<Arc<dyn Executor>>,
    connection: Option<Arc<dyn ServiceConnection<dyn Remote>>>,
}

#[derive(Default)]
struct TestBinding {
    state: Mutex<TestBindingState>,
}

impl TestBinding {
    fn connect(&self, value: i32, binder: Arc<TestBinder>) {
        let (executor, connection) = {
            let state = self.state.lock().unwrap();
            (
                state.executor.clone().unwrap(),
                state.connection.clone().unwrap(),
            )
        };
        executor
            .execute(Box::new(move || {
                let interface: Arc<dyn Remote> = Arc::new(RemoteImpl(value));
                connection.on_service_connected(ConnectedService { interface, binder });
            }))
            .unwrap();
    }

    fn disconnect(&self) {
        let (executor, connection) = {
            let state = self.state.lock().unwrap();
            (
                state.executor.clone().unwrap(),
                state.connection.clone().unwrap(),
            )
        };
        executor
            .execute(Box::new(move || connection.on_service_disconnected()))
            .unwrap();
    }
}

impl ServiceBinding<dyn Remote> for TestBinding {
    fn bind(
        &self,
        flags: u32,
        executor: Arc<dyn Executor>,
        connection: Arc<dyn ServiceConnection<dyn Remote>>,
    ) -> Result<bool, CallbackFailure> {
        let mut state = self.state.lock().unwrap();
        state.binds.push(flags);
        state.executor = Some(executor);
        state.connection = Some(connection);
        Ok(true)
    }

    fn unbind(&self) -> Result<(), ServiceUnbindError> {
        self.state.lock().unwrap().unbinds += 1;
        Ok(())
    }
}

struct Runtime {
    main: Handler,
    jobs: Handler,
    jobs_tid: i32,
    jobs_thread: thread::JoinHandle<()>,
}

impl Runtime {
    fn new() -> Self {
        // AndroidFuture uses one non-quittable process main Looper. Reuse it across the
        // existing tests instead of substituting a fresh per-test timeout Handler.
        static MAIN: Mutex<Option<Handler>> = Mutex::new(None);
        let mut main = MAIN.lock().unwrap();
        if main.is_none() {
            let (sender, receiver) = mpsc::channel();
            thread::Builder::new().name("connector-main".to_owned()).spawn(move || {

                let looper = Looper::prepare_main_thread().unwrap();
                sender.send(Handler::new(&looper)).unwrap();
                looper.run().unwrap();
            }).unwrap();
            *main = Some(receiver.recv().unwrap());
        }
        let (sender, receiver) = mpsc::channel();
        let jobs_thread = thread::Builder::new().name("connector-jobs".to_owned()).spawn(move || {
            let looper = Looper::prepare_current_thread().unwrap();
            sender.send((Handler::new(&looper), current_thread_tid())).unwrap();
            looper.run().unwrap();
        }).unwrap();
        let (jobs, jobs_tid) = receiver.recv().unwrap();
        Self { main: main.as_ref().unwrap().clone(), jobs, jobs_tid, jobs_thread }
    }

    fn connector(
        &self,
        binding: Arc<TestBinding>,
        disconnect_timeout_millis: Option<u64>,
        request_timeout_millis: Option<u64>,
    ) -> ServiceConnector<dyn Remote> {
        ServiceConnector::new(
            binding,
            &self.jobs,
            &self.main,
            ServiceConnectorConfig {
                binding_flags: 0x40,
                disconnect_timeout_millis,
                request_timeout_millis,
            },
        )
    }

    fn shutdown(self) {
        self.jobs.queue().quit(false).unwrap();
        self.jobs_thread.join().unwrap();
    }
}

#[test]
fn queues_in_order_binds_once_and_runs_on_injected_job_handler() {
    let runtime = Runtime::new();
    let binding = Arc::new(TestBinding::default());
    let connector = runtime.connector(Arc::clone(&binding), None, Some(1_000));
    let job_tid = runtime.jobs_tid;
    let (sender, receiver) = mpsc::channel();
    for expected in [1, 2, 3] {
        let sender = sender.clone();
        assert!(connector.run(move |service| {
            sender
                .send((
                    expected,
                    service.value(),
                    native_handler_runtime::current_thread_tid(),
                ))
                .unwrap();
            Ok(())
        }));
    }
    thread::sleep(Duration::from_millis(20));
    assert_eq!(binding.state.lock().unwrap().binds, vec![0x41]);
    binding.connect(9, Arc::new(TestBinder::default()));
    let results = [
        receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
        receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
        receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
    ];
    assert_eq!(results[0].0, 1);
    assert_eq!(results[1].0, 2);
    assert_eq!(results[2].0, 3);
    assert!(results.iter().all(|result| result.1 == 9));
    assert!(job_tid > 0 && results.iter().all(|result| result.2 == job_tid));
    connector.unbind();
    thread::sleep(Duration::from_millis(20));
    runtime.shutdown();
}

#[test]
fn asynchronous_completion_defers_idle_unbind_and_timeout_fails_once() {
    let runtime = Runtime::new();
    let binding = Arc::new(TestBinding::default());
    let connector = runtime.connector(Arc::clone(&binding), Some(20), Some(60));
    let promise_slot = Arc::new(Mutex::new(None));
    let promise_out = Arc::clone(&promise_slot);
    let _future = connector.post_async(move |_service, promise: ServicePromise<bool>| {
        *promise_out.lock().unwrap() = Some(promise);
        Ok(())
    });
    thread::sleep(Duration::from_millis(10));
    binding.connect(1, Arc::new(TestBinder::default()));
    thread::sleep(Duration::from_millis(35));
    assert_eq!(binding.state.lock().unwrap().unbinds, 0);
    promise_slot.lock().unwrap()
        .take()
        .unwrap()
        .complete(true);
    thread::sleep(Duration::from_millis(40));
    assert_eq!(binding.state.lock().unwrap().unbinds, 1);

    let timed_out = connector.post_for_result(|service| Ok(service.value()));
    let (sender, receiver) = mpsc::channel();
    timed_out.when_complete(None, move |result| sender.send(result).unwrap());
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
        Err(ServiceConnectorError::RequestTimedOut)
    );
    runtime.shutdown();
}

struct Lifecycle {
    events: Mutex<Vec<&'static str>>,
}

impl ServiceLifecycleCallbacks<dyn Remote> for Lifecycle {
    fn on_connected(&self, _service: Arc<dyn Remote>) {
        self.events.lock().unwrap().push("connected");
    }

    fn on_disconnected(&self, _service: Arc<dyn Remote>) {
        self.events.lock().unwrap().push("disconnected");
    }

    fn on_binder_died(&self) {
        self.events.lock().unwrap().push("died");
    }
}

#[test]
fn disconnect_waits_for_reconnect_while_binder_death_unbinds_without_disconnect_callback() {
    let runtime = Runtime::new();
    let binding = Arc::new(TestBinding::default());
    let connector = runtime.connector(Arc::clone(&binding), None, Some(1_000));
    let lifecycle = Arc::new(Lifecycle {
        events: Mutex::new(Vec::new()),
    });
    connector.set_service_lifecycle_callbacks(Some(lifecycle.clone()));
    assert!(connector.run(|_| Ok(())));
    thread::sleep(Duration::from_millis(10));
    let first_binder = Arc::new(TestBinder::default());
    binding.connect(1, Arc::clone(&first_binder));
    thread::sleep(Duration::from_millis(20));
    binding.disconnect();
    thread::sleep(Duration::from_millis(20));
    assert!(connector.run(|_| Ok(())));
    thread::sleep(Duration::from_millis(20));
    assert_eq!(binding.state.lock().unwrap().binds.len(), 1);
    let second_binder = Arc::new(TestBinder::default());
    binding.connect(2, Arc::clone(&second_binder));
    thread::sleep(Duration::from_millis(20));
    second_binder.die();
    thread::sleep(Duration::from_millis(30));
    assert_eq!(
        *lifecycle.events.lock().unwrap(),
        vec!["connected", "disconnected", "connected", "died"]
    );
    assert_eq!(binding.state.lock().unwrap().unbinds, 0);
    runtime.shutdown();
}
