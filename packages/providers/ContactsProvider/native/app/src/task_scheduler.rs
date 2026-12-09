// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ContactsTaskScheduler: one lazily started HandlerThread per scheduler,
//! with the original 60-second quit Runnable on that same Handler.
use native_application_abi::SourceBinding;
use native_handler_runtime::{
    callback_failure_from_io, CallbackFailure, CallbackToken, Handler, HandlerError, HandlerThread,
    MessageOptions, TypedEventDispatcher, TypedHandler,
};
use native_monitor_client::Monitor;
use native_thread_client::Thread;
use once_cell::sync::OnceCell;
use std::sync::{
    atomic::{AtomicI32, Ordering},
    Arc, Mutex, MutexGuard,
};

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

// AbstractContactsProvider.VERBOSE_LOGGING is an original class-owned snapshot.
pub(crate) fn verbose_logging() -> bool {
    static VERBOSE: OnceCell<bool> = OnceCell::new();
    *VERBOSE.get_or_init(|| native_log_output::is_loggable("ContactsProvider", 2))
}

pub(crate) trait PerformTask<A>: Send + Sync + 'static {
    fn on_perform_task(
        self: Arc<Self>,
        task_id: i32,
        argument: Option<A>,
    ) -> Result<(), CallbackFailure>;
}

enum Kind<A> {
    Task(i32, Option<A>),
    Quit,
}

// A queued Message originally retains its MyHandler/anonymous outer owner. Keep that
// actual owner on the queued event, not as a permanent Scheduler -> Handler -> owner cycle.
struct Event<A: Send + 'static> {
    scheduler: Arc<TaskScheduler<A>>,
    owner: Arc<dyn PerformTask<A>>,
    kind: Kind<A>,
}

struct Dispatch;
impl<A: Send + 'static> TypedEventDispatcher<Event<A>> for Dispatch {
    fn dispatch(&self, event: Event<A>) {
        self.try_dispatch(event)
            .expect("ContactsTaskScheduler callback failed");
    }

    fn try_dispatch(&self, event: Event<A>) -> Result<(), CallbackFailure> {
        match event.kind {
            Kind::Task(task_id, argument) => {
                event.scheduler.log_thread(" dispatching ", Some(task_id))?;
                event.owner.on_perform_task(task_id, argument)
            }
            Kind::Quit => event.scheduler.stop_thread(),
        }
    }
}

struct State<A: Send + 'static> {
    thread: Option<Arc<HandlerThread>>,
    // Retains the same actual Thread behind the published Looper for Thread.toString.
    peer: Option<Thread>,
    handler: Option<TypedHandler<Event<A>>>,
}

pub(crate) struct TaskScheduler<A: Send + 'static> {
    monitor: Monitor,
    state: Mutex<State<A>>,
    name: Vec<u16>,
    sequence: AtomicI32,
    quitter: CallbackToken,
    source: SourceBinding,
}

fn accepted(result: Result<(), HandlerError>) -> Result<(), CallbackFailure> {
    // sendEmptyMessage/sendMessage/postDelayed return false on a quit queue. The
    // original caller ignores that boolean and still performs the following operations.
    match result {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(HandlerError::CallbackFailed(error)) => Err(error),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

impl<A: Send + 'static> TaskScheduler<A> {
    pub(crate) fn new(name: &[u16], source: &SourceBinding) -> Arc<Self> {
        Arc::new(Self {
            monitor: Monitor::new(),
            state: Mutex::new(State {
                thread: None,
                peer: None,
                handler: None,
            }),
            name: name.to_vec(),
            sequence: AtomicI32::new(0),
            quitter: CallbackToken::new(),
            source: source.clone(),
        })
    }

    pub(crate) fn schedule(
        self: &Arc<Self>,
        owner: Arc<dyn PerformTask<A>>,
        task_id: i32,
        argument: Option<A>,
    ) -> Result<(), CallbackFailure> {
        let _guard = self.monitor.enter();
        if lock(&self.state).thread.is_none() {
            let number = self.sequence.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
            let thread = Arc::new(
                HandlerThread::construct(format!("Worker-{number}"), 0)
                    .map_err(callback_failure_from_io)?,
            );
            // Original partial commit: mThread is assigned before start/getLooper/new MyHandler.
            lock(&self.state).thread = Some(thread.clone());
            thread
                .start_constructed()
                .map_err(callback_failure_from_io)?;
            let queue = thread.looper_queue();
            let handler = Handler::new_on_queue(queue.as_ref())?;
            let peer = queue
                .as_ref()
                .expect("successful Handler requires non-null Looper")
                .looper_thread();
            {
                let mut state = lock(&self.state);
                state.peer = Some(peer);
                state.handler = Some(handler.typed(Arc::new(Dispatch)));
            }
            self.log_thread(" started.", None)?;
        }
        let handler = lock(&self.state)
            .handler
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // The scheduler's field is only the inward SAME LoadedApk issuer. The
        // resident Message obtains its outward code root before acceptance and
        // keeps it beyond payload/dispatcher destruction, including rejection.
        let source = self.source.rooted().ok_or_else(|| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other,
                "ContactsTaskScheduler lost its original loaded code issuer",
            ))
        })?;
        accepted(handler.send_delayed_with_source(
            Event {
                scheduler: self.clone(),
                owner: owner.clone(),
                kind: Kind::Task(task_id, argument),
            },
            0,
            MessageOptions {
                what: task_id,
                ..Default::default()
            },
            &source,
        ))?;
        handler.handler().remove_callbacks(self.quitter, None);
        accepted(handler.send_delayed_with_source(
            Event {
                scheduler: self.clone(),
                owner,
                kind: Kind::Quit,
            },
            60_000,
            MessageOptions {
                callback_token: Some(self.quitter),
                ..Default::default()
            },
            &source,
        ))
    }

    fn stop_thread(&self) -> Result<(), CallbackFailure> {
        let _guard = self.monitor.enter();
        self.log_thread(" stopping...", None)?;
        let thread = lock(&self.state).thread.clone();
        if let Some(thread) = thread {
            thread.quit(false).map_err(|error| match error {
                native_handler_runtime::LooperError::CallbackFailed(original) => original,
                other => CallbackFailure::new(other),
            })?;
        }
        // Original production stopThread does not join. Drop storage borrows before
        // releasing callback handles; the dispatch's resident source stays outside them.
        let (thread, peer, handler) = {
            let mut state = lock(&self.state);
            (state.thread.take(), state.peer.take(), state.handler.take())
        };
        drop(thread);
        drop(peer);
        drop(handler);
        Ok(())
    }

    fn log_thread(&self, suffix: &str, task_id: Option<i32>) -> Result<(), CallbackFailure> {
        if !verbose_logging() {
            return Ok(());
        }
        let peer = lock(&self.state).peer.clone();
        let thread = match peer {
            Some(peer) => peer
                .java_to_string_utf16()
                .expect("original retained Thread String"),
            None => "null".encode_utf16().collect(),
        };
        let mut message: Vec<u16> = "[".encode_utf16().collect();
        message.extend_from_slice(&self.name);
        message.extend("] ".encode_utf16());
        message.extend(thread);
        message.extend(suffix.encode_utf16());
        if let Some(task_id) = task_id {
            message.extend(task_id.to_string().encode_utf16());
        }
        native_log_output::verbose_nullable(
            native_log_output::MAIN,
            Some(&"ContactsTaskScheduler".encode_utf16().collect::<Vec<_>>()),
            Some(&message),
        )?;
        Ok(())
    }
}
