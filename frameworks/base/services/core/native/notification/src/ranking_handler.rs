// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NMS's one original `ranker` HandlerThread and RankingHandlerWorker.
//!
//! The Thread object is constructed with NMS, started only in NMS.onStart before init, and
//! `getLooper` is first requested at the original RankingHandlerWorker construction point.
//! Sorting runs on that queue, not on WorkerHandler's main Looper or a newly invented thread.

use crate::notification_manager_service::notification_lists::RankingSort;
use native_framework::native_handler_runtime::{
    CallbackFailure, HandlerError, HandlerThread, MessageOptions, TypedEventDispatcher,
    TypedHandler,
};
use once_cell::sync::OnceCell as OnceLock;
use std::sync::{Arc, Weak};

const MESSAGE_RANKING_SORT: i32 = 1001;
const THREAD_PRIORITY_BACKGROUND: i32 = 10;

pub(in crate::notification_manager_service) trait RankingActions: Send + Sync {
    /// NMS `handleRankingSort`, including the original mNotificationLock and listener update.
    fn handle_ranking_sort(&self) -> Result<(), CallbackFailure>;
}

enum RankingEvent {
    Sort,
}

struct RankingDispatch(Weak<dyn RankingActions>);
impl TypedEventDispatcher<RankingEvent> for RankingDispatch {
    fn dispatch(&self, event: RankingEvent) {
        self.try_dispatch(event)
            .expect("NMS RankingHandler direct dispatch failed");
    }
    fn try_dispatch(&self, event: RankingEvent) -> Result<(), CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(|| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "NotificationManagerService released before ranking dispatch",
            ))
        })?;
        match event {
            RankingEvent::Sort => owner.handle_ranking_sort(),
        }
    }
}

pub(in crate::notification_manager_service) struct RankingHandlerWorker {
    thread: HandlerThread,
    events: OnceLock<TypedHandler<RankingEvent>>,
}

impl RankingHandlerWorker {
    /// Original field initializer `new HandlerThread("ranker", THREAD_PRIORITY_BACKGROUND)`.
    pub(in crate::notification_manager_service) fn construct() -> Result<Self, CallbackFailure> {
        Ok(Self {
            thread: HandlerThread::construct("ranker", THREAD_PRIORITY_BACKGROUND)
                .map_err(CallbackFailure::new)?,
            events: OnceLock::new(),
        })
    }

    /// First onStart statement after SnoozeHelper and systemDir evaluation. The later Worker
    /// and review-permission resource reads must still occur before RankingHandler creation.
    pub(in crate::notification_manager_service) fn start_thread_on_nms_on_start(&self) -> Result<(), CallbackFailure> {
        self.thread
            .start_constructed()
            .map_err(CallbackFailure::new)
    }

    /// `new RankingHandlerWorker(mRankingThread.getLooper())` in init's argument evaluation,
    /// after constructing the main WorkerHandler and reading review-permission configuration.
    pub(in crate::notification_manager_service) fn create_handler_at_init(
        &self,
        owner: Weak<dyn RankingActions>,
    ) -> Result<(), CallbackFailure> {
        let queue = self.thread.looper_queue().ok_or_else(|| {
            native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER,
                    Some("mRankingThread.getLooper()"),
                ),
            )
        })?;
        let handler = queue.create_handler(false, false);
        self.events
            .set(handler.typed(Arc::new(RankingDispatch(owner))))
            .map_err(|_| {
                CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "RankingHandlerWorker already initialized",
                ))
            })
    }
}

impl RankingSort for RankingHandlerWorker {
    /// Java requestSort removes existing MESSAGE_RANKING_SORT first, then sends one new message.
    /// Handler.sendMessage's false result on a quitting queue is ignored by the original caller.
    fn request_sort(&self) -> Result<(), CallbackFailure> {
        let events = self.events.get().ok_or_else(|| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "RankingHandlerWorker called before onStart",
            ))
        })?;
        events.handler().remove_messages(MESSAGE_RANKING_SORT);
        match events.send(
            RankingEvent::Sort,
            MessageOptions {
                what: MESSAGE_RANKING_SORT,
                ..MessageOptions::default()
            },
        ) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}
