// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NMS `WorkerHandler` on the constructing system_server main Looper.
//!
//! Cancel is posted on this same Handler, not a synchronous mutation from
//! Framework NotificationManager or a new worker thread. Ranking has its distinct `ranker`
//! HandlerThread; policy save has the original IoThread Handler.

use native_framework::native_handler_runtime::{
    CallbackFailure, CallbackToken, Handler, HandlerError, Looper,
    MessageOptions, TypedEventDispatcher, TypedHandler,
};
use std::sync::{Arc, Weak};
use crate::notification_manager_service::notification_record::NotificationRecord;
use crate::notification_manager_service::notification_post_tracker::PostNotificationTracker;

const MESSAGE_SEND_RANKING_UPDATE: i32 = 4;

pub(in crate::notification_manager_service) struct EnqueueNotification {
    pub(in crate::notification_manager_service) user_id: i32,
    pub(in crate::notification_manager_service) record: Arc<std::sync::Mutex<NotificationRecord>>,
    // Original EnqueueNotificationRunnable input. BubbleMetadata is actually null on the
    // reached notification, so its consumer returns before reading this retained argument.
    pub(in crate::notification_manager_service) _retained_is_app_foreground: bool,
    pub(in crate::notification_manager_service) tracker: Arc<PostNotificationTracker>,
}
pub(in crate::notification_manager_service) struct PostNotification {
    pub(in crate::notification_manager_service) key: Vec<u16>,
    pub(in crate::notification_manager_service) package: String,
    pub(in crate::notification_manager_service) uid: i32,
    pub(in crate::notification_manager_service) tracker: Arc<PostNotificationTracker>,
}

/// The original `CancelNotificationRunnable` constructor inputs. `tag` stays nullable UTF-16;
/// `reason`, flags, rank/count and elapsed-time are sampled at the original binder callsite.
pub(in crate::notification_manager_service) struct CancelNotification {
    pub(in crate::notification_manager_service) calling_uid: i32,
    pub(in crate::notification_manager_service) calling_pid: i32,
    pub(in crate::notification_manager_service) package: String,
    pub(in crate::notification_manager_service) tag: Option<Vec<u16>>,
    pub(in crate::notification_manager_service) id: i32,
    pub(in crate::notification_manager_service) must_have_flags: i32,
    pub(in crate::notification_manager_service) must_not_have_flags: i32,
    pub(in crate::notification_manager_service) send_delete: bool,
    pub(in crate::notification_manager_service) user_id: i32,
    pub(in crate::notification_manager_service) reason: i32,
    pub(in crate::notification_manager_service) rank: i32,
    pub(in crate::notification_manager_service) count: i32,
    pub(in crate::notification_manager_service) elapsed_time_ms: i64,
    pub(in crate::notification_manager_service) callback_identity: CallbackToken,
}

pub(in crate::notification_manager_service) trait WorkerActions: Send + Sync {
    fn run_enqueue(&self, request: EnqueueNotification) -> Result<bool, CallbackFailure>;
    fn run_post(&self, request: PostNotification) -> Result<bool, CallbackFailure>;
    fn run_cancel(&self, request: CancelNotification) -> Result<(), CallbackFailure>;
    fn run_ranking_update(&self) -> Result<(), CallbackFailure>;
    fn run_package_changed(&self, package: String, user: i32, uid: i32) -> Result<(), CallbackFailure>;
}

type DelayedCallback = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>;
struct DelayedCallbackDispatch;
impl TypedEventDispatcher<DelayedCallback> for DelayedCallbackDispatch {
    fn dispatch(&self, callback: DelayedCallback) {
        self.try_dispatch(callback).expect("NMS Handler.postDelayed callback failed");
    }
    fn try_dispatch(&self, callback: DelayedCallback) -> Result<(), CallbackFailure> {
        callback()
    }
}

enum WorkerEvent {
    Enqueue(EnqueueNotification),
    Post(PostNotification),
    Cancel(CancelNotification),
    RankingUpdate,
    PackageChanged { package: String, user: i32, uid: i32 },
}

struct WorkerDispatch(Weak<dyn WorkerActions>);
impl TypedEventDispatcher<WorkerEvent> for WorkerDispatch {
    fn dispatch(&self, event: WorkerEvent) {
        // Looper's normal path invokes try_dispatch and preserves the owner's CallbackFailure;
        // direct dispatch is only the trait's non-fallible compatibility entry.
        self.try_dispatch(event)
            .expect("NMS WorkerHandler direct dispatch failed");
    }
    fn try_dispatch(&self, event: WorkerEvent) -> Result<(), CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(|| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "NotificationManagerService released before WorkerHandler dispatch",
            ))
        })?;
        match event {
            WorkerEvent::Enqueue(request) => {
                let tracker = request.tracker.clone();
                let result = owner.run_enqueue(request);
                if !matches!(result, Ok(true)) { tracker.cancel()?; }
                result.map(|_| ())
            }
            WorkerEvent::Post(request) => {
                let tracker = request.tracker.clone();
                let result = owner.run_post(request);
                if !matches!(result, Ok(true)) { tracker.cancel()?; }
                result.map(|_| ())
            }
            WorkerEvent::Cancel(request) => owner.run_cancel(request),
            WorkerEvent::RankingUpdate => owner.run_ranking_update(),
            WorkerEvent::PackageChanged { package, user, uid } => owner.run_package_changed(package, user, uid),
        }
    }
}

pub(in crate::notification_manager_service) struct WorkerHandler {
    events: TypedHandler<WorkerEvent>,
}

impl WorkerHandler {
    pub(in crate::notification_manager_service) fn schedule_ranking_update(&self) -> Result<(), CallbackFailure> {
        if self.events.handler().has_messages(MESSAGE_SEND_RANKING_UPDATE, None) {
            return Ok(());
        }
        self.send(WorkerEvent::RankingUpdate, MessageOptions {
            what: MESSAGE_SEND_RANKING_UPDATE,
            ..MessageOptions::default()
        })
    }

    pub(in crate::notification_manager_service) fn schedule_package_changed(&self, package: String, user: i32, uid: i32)
        -> Result<(), CallbackFailure> {
        self.send(WorkerEvent::PackageChanged { package, user, uid }, MessageOptions::default())
    }

    pub(in crate::notification_manager_service) fn schedule_enqueue(&self, request: EnqueueNotification) -> Result<(), CallbackFailure> {
        self.send(WorkerEvent::Enqueue(request), MessageOptions::default())
    }

    pub(in crate::notification_manager_service) fn schedule_post(&self, request: PostNotification, delay_ms: u64)
        -> Result<(), CallbackFailure> {
        match self.events.send_delayed(WorkerEvent::Post(request), delay_ms, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    /// Original `new WorkerHandler(Looper.myLooper())`: reject a host call from another thread;
    /// construct one distinct synchronous Handler on the already-prepared main queue.
    pub(in crate::notification_manager_service) fn new_on_start(owner: Weak<dyn WorkerActions>) -> Result<Self, CallbackFailure> {
        if !Looper::is_current_main_thread() {
            return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER,
                    Some("WorkerHandler requires the current system_server main Looper"),
                ),
            ));
        }
        let handler = Looper::main_handler().ok_or_else(|| {
            native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER,
                    Some("Looper.myLooper()"),
                ),
            )
        })?;
        Ok(Self {
            events: handler.typed(Arc::new(WorkerDispatch(owner))),
        })
    }

    /// `scheduleCancelNotification` tests the *same Runnable* callback identity before post.
    pub(in crate::notification_manager_service) fn schedule_cancel(
        &self,
        request: CancelNotification,
    ) -> Result<(), CallbackFailure> {
        if self
            .events
            .handler()
            .has_callback(request.callback_identity, None)
        {
            return Ok(());
        }
        let identity = request.callback_identity;
        self.send(
            WorkerEvent::Cancel(request),
            MessageOptions {
                callback_token: Some(identity),
                ..MessageOptions::default()
            },
        )
    }

    pub(in crate::notification_manager_service) fn handler(&self) -> Handler {
        self.events.handler().clone()
    }

    /// StrongAuthTracker exit posts one Runnable per retained Record on this same synchronous
    /// NMS Handler, with 20 ms added between callbacks. A quitting queue's false result is
    /// ignored by Java Handler.postDelayed; all other queue failures remain exceptional.
    pub(in crate::notification_manager_service) fn post_delayed_callback(&self, delay_ms: u64, callback: DelayedCallback)
        -> Result<(), CallbackFailure> {
        let callbacks = self.events.handler().typed(Arc::new(DelayedCallbackDispatch));
        match callbacks.send_delayed(callback, delay_ms, MessageOptions {
            callback_token: Some(CallbackToken::new()),
            ..MessageOptions::default()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn send(&self, event: WorkerEvent, options: MessageOptions) -> Result<(), CallbackFailure> {
        match self.events.send(event, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}
