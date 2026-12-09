// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UserManagerService events attached to the existing system_server main Looper.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_user_runtime;

use native_framework::native_handler_runtime::{
    Handler, HandlerError, MessageOptions, ObjectToken, TypedEventDispatcher, TypedHandler,
};
#[cfg(test)]
use native_handler_runtime::{Looper, LooperError, PollResult};
use crate::native_user_state::{
    DeferredUserWrite, DevicePolicyRestrictionsTransition, RestrictionEffect,
    RestrictionTransition, WRITE_USER_DELAY_MILLIS,
};
use std::fmt;
#[cfg(test)]
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const WRITE_USER_MSG: i32 = 1;
const WRITE_USER_LIST_MSG: i32 = 2;
const POSTED_RESTRICTION_CALLBACK: i32 = 0;
const REAPPLY_RUNNING_USER_RESTRICTIONS_CALLBACK: i32 = 3;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub trait UserMainHandlerSink: Send + Sync {
    /// Runs under the service's Package-before-User lock topology on the main thread.
    fn flush_deferred_user_write(&self, write: DeferredUserWrite) -> Result<(), String>;

    /// Applies one already-ordered AppOps or restriction-propagation callback on the main thread.
    fn dispatch_user_restriction_effect(&self, effect: RestrictionEffect) -> Result<(), String>;

    /// Implements the runnable posted by `applyUserRestrictionsForAllUsersLR()`.
    ///
    /// It must obtain AMS's running-user snapshot before taking the User restrictions lock, then
    /// call `UserRegistry::reapply_user_restrictions` for each ID and enqueue every result through
    /// its retained `UserMainHandlerHandle`.  Re-enqueuing (rather than invoking effects inline)
    /// retains Java Handler order: direct local-policy callbacks already queued stay ahead of
    /// these callbacks.
    fn reapply_restrictions_for_running_users(&self) -> Result<(), String>;
}

/// UserManagerInternal visibility listener retained by the original User mediator.
pub trait UserVisibilityListener: Send + Sync {
    /// Called on the mediator's system_server main Handler, not the notifying caller.
    fn on_user_visibility_changed(&self, user_id: i32, visible: bool) -> Result<(), String>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UserMainHandlerDiagnostic {
    SinkReleased,
    DeferredWriteFailed {
        write: DeferredUserWrite,
        error: String,
    },
    RestrictionEffectFailed {
        effect: RestrictionEffect,
        error: String,
    },
    RunningUserRestrictionReapplyFailed {
        error: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UserMainHandlerError {
    QueueClosed,
    LooperUnavailable,
    WrongThread,
    PollFailed,
}

impl fmt::Display for UserMainHandlerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QueueClosed => formatter.write_str("User main Handler queue has quit"),
            Self::LooperUnavailable => formatter.write_str("system_server main Looper unavailable"),
            Self::WrongThread => formatter.write_str("User main Handler dispatched off its owner"),
            Self::PollFailed => formatter.write_str("system_server main Looper poll failed"),
        }
    }
}

impl std::error::Error for UserMainHandlerError {}

#[derive(Clone)]
enum UserMainEvent {
    Write(DeferredUserWrite),
    Restriction(RestrictionEffect),
    ReapplyRunningUserRestrictions,
    Visibility { listener: Arc<dyn UserVisibilityListener>, user_id: i32, visible: bool },
}

#[derive(Default)]
struct QueueState {
    quitting: bool,
    dispatched_events: u64,
    diagnostics: Vec<UserMainHandlerDiagnostic>,
}

struct QueueShared {
    state: Mutex<QueueState>,
    sink: Mutex<Option<Weak<dyn UserMainHandlerSink>>>,
}

#[derive(Clone)]
pub struct UserMainHandlerHandle {
    shared: Arc<QueueShared>,
    handler: TypedHandler<UserMainEvent>,
    owner_token: ObjectToken,
}

impl UserMainHandlerHandle {
    /// The original User MainHandler identity, used by Context's receiver dispatcher.
    pub fn handler(&self) -> Handler {
        self.handler.handler().clone()
    }

    pub fn schedule_write(&self, write: DeferredUserWrite) -> Result<(), UserMainHandlerError> {
        self.schedule_write_after(write, WRITE_USER_DELAY_MILLIS)
    }

    fn schedule_write_after(
        &self,
        write: DeferredUserWrite,
        delay_millis: u64,
    ) -> Result<(), UserMainHandlerError> {
        if lock_unpoisoned(&self.shared.state).quitting {
            return Err(UserMainHandlerError::QueueClosed);
        }
        let (what, equality_key) = write_message_key(&write);
        let already_scheduled = match equality_key {
            Some(key) => self.handler.handler().has_equal_messages(what, Some(key)),
            None => self.handler.handler().has_messages(what, None),
        };
        if already_scheduled {
            return Ok(());
        }
        self.handler
            .send_delayed(
                UserMainEvent::Write(write),
                delay_millis,
                MessageOptions {
                    what,
                    object_token: Some(self.owner_token),
                    object_equality_key: equality_key,
                    ..MessageOptions::default()
                },
            )
            .map_err(map_handler_error)
    }

    pub fn enqueue_restriction_transition(
        &self,
        transition: RestrictionTransition,
    ) -> Result<(), UserMainHandlerError> {
        if let Some(write) = transition.deferred_write {
            self.schedule_write(write)?;
        }
        for effect in transition.main_handler_effects {
            self.handler
                .send(
                    UserMainEvent::Restriction(effect),
                    MessageOptions {
                        what: POSTED_RESTRICTION_CALLBACK,
                        object_token: Some(self.owner_token),
                        ..MessageOptions::default()
                    },
                )
                .map_err(map_handler_error)?;
        }
        Ok(())
    }

    /// Enqueues the exact asynchronous/direct split of a DevicePolicy replacement.
    ///
    /// The first event obtains AMS's running users only when this User Handler executes.  The
    /// direct transitions were computed under the original User restriction lock and are then
    /// appended in API-34 `updatedUserIds` order, including intentionally duplicated local IDs.
    pub fn enqueue_device_policy_restrictions_transition(
        &self,
        transition: DevicePolicyRestrictionsTransition,
    ) -> Result<(), UserMainHandlerError> {
        if transition.reapply_all_running_users {
            self.enqueue_running_user_restriction_reapply()?;
        }
        for direct in transition.direct_restriction_transitions {
            self.enqueue_restriction_transition(direct)?;
        }
        Ok(())
    }

    /// Posts one non-coalesced `applyUserRestrictionsForAllUsersLR()` runnable.  User removal
    /// uses this when removing a local DevicePolicy entry, and it intentionally shares the same
    /// main-Handler identity and token as User's other restriction work.
    pub fn enqueue_running_user_restriction_reapply(&self) -> Result<(), UserMainHandlerError> {
        self.handler
            .send(
                UserMainEvent::ReapplyRunningUserRestrictions,
                MessageOptions {
                    what: REAPPLY_RUNNING_USER_RESTRICTIONS_CALLBACK,
                    object_token: Some(self.owner_token),
                    ..MessageOptions::default()
                },
            )
            .map_err(map_handler_error)
    }

    /// Posts one Runnable per listener, retaining that object until dispatch even after removal.
    pub fn post_user_visibility_changed(&self, listener: Arc<dyn UserVisibilityListener>,
        user_id: i32, visible: bool) -> Result<(), UserMainHandlerError> {
        self.handler.send(
            UserMainEvent::Visibility { listener, user_id, visible },
            MessageOptions { what: 0, object_token: Some(self.owner_token),
                ..MessageOptions::default() },
        ).map_err(map_handler_error)
    }

    #[cfg(test)]
    fn schedule_write_now_for_test(
        &self,
        write: DeferredUserWrite,
    ) -> Result<(), UserMainHandlerError> {
        self.schedule_write_after(write, 0)
    }
}

pub struct UserMainHandlerQueue {
    shared: Arc<QueueShared>,
    handler: TypedHandler<UserMainEvent>,
    owner_token: ObjectToken,
    #[cfg(test)]
    test_looper: Option<Looper>,
}

impl UserMainHandlerQueue {
    /// `system_server_main_handler` is the process host's existing main Handler.  User creates a
    /// distinct Handler identity on that same Looper, matching `new MainHandler()`.
    pub fn attach_handler(
        system_server_main_handler: Handler,
        sink: Arc<dyn UserMainHandlerSink>,
    ) -> Self {
        Self::attach_handler_inner(system_server_main_handler, sink)
    }

    /// Test-only Looper attachment.  Product User services must attach to the existing
    /// system_server main Handler through [`Self::attach_handler`] and never prepare a second
    /// Looper or thread.
    #[cfg(test)]
    fn attach_current_thread(sink: Arc<dyn UserMainHandlerSink>) -> io::Result<Self> {
        let looper = Looper::prepare_current_thread()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let main_handler = Handler::new(&looper);
        let mut queue = Self::attach_handler_inner(main_handler, sink);
        queue.test_looper = Some(looper);
        Ok(queue)
    }

    fn attach_handler_inner(
        system_server_main_handler: Handler,
        sink: Arc<dyn UserMainHandlerSink>,
    ) -> Self {
        let shared = Arc::new(QueueShared {
            state: Mutex::new(QueueState::default()),
            sink: Mutex::new(Some(Arc::downgrade(&sink))),
        });
        let handler = system_server_main_handler.create_handler(false, false);
        let dispatcher: Arc<dyn TypedEventDispatcher<UserMainEvent>> = Arc::new(UserDispatcher {
            shared: Arc::downgrade(&shared),
        });
        let typed_handler = handler.typed(dispatcher);
        Self {
            shared,
            handler: typed_handler,
            owner_token: ObjectToken::new(),
            #[cfg(test)]
            test_looper: None,
        }
    }

    pub fn handle(&self) -> UserMainHandlerHandle {
        UserMainHandlerHandle {
            shared: Arc::clone(&self.shared),
            handler: self.handler.clone(),
            owner_token: self.owner_token,
        }
    }

    pub fn diagnostics(&self) -> Vec<UserMainHandlerDiagnostic> {
        lock_unpoisoned(&self.shared.state).diagnostics.clone()
    }

    #[cfg(test)]
    fn dispatch_ready(&self) -> Result<usize, UserMainHandlerError> {
        self.ensure_owner_thread()?;
        let looper = self
            .test_looper
            .as_ref()
            .ok_or(UserMainHandlerError::LooperUnavailable)?;
        let before = lock_unpoisoned(&self.shared.state).dispatched_events;
        while let PollResult::Dispatched = looper.poll_once(0).map_err(map_looper_error)? {}
        let after = lock_unpoisoned(&self.shared.state).dispatched_events;
        Ok(after.saturating_sub(before) as usize)
    }

    pub fn shutdown(&self) {
        let should_remove = {
            let mut state = lock_unpoisoned(&self.shared.state);
            if state.quitting {
                false
            } else {
                state.quitting = true;
                true
            }
        };
        if should_remove {
            let _ = self
                .handler
                .handler()
                .remove_callbacks_and_messages(Some(self.owner_token));
        }
    }

    #[cfg(test)]
    fn ensure_owner_thread(&self) -> Result<(), UserMainHandlerError> {
        if self.handler.handler().is_current_thread() {
            Ok(())
        } else {
            Err(UserMainHandlerError::WrongThread)
        }
    }
}

impl Drop for UserMainHandlerQueue {
    fn drop(&mut self) {
        self.shutdown();
        *lock_unpoisoned(&self.shared.sink) = None;
    }
}

struct UserDispatcher {
    shared: Weak<QueueShared>,
}

impl TypedEventDispatcher<UserMainEvent> for UserDispatcher {
    fn dispatch(&self, event: UserMainEvent) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        if lock_unpoisoned(&shared.state).quitting {
            return;
        }
        let sink = lock_unpoisoned(&shared.sink)
            .as_ref()
            .and_then(Weak::upgrade);
        let diagnostic = match (sink, event) {
            (None, _) => Some(UserMainHandlerDiagnostic::SinkReleased),
            (Some(sink), UserMainEvent::Write(write)) => sink
                .flush_deferred_user_write(write.clone())
                .err()
                .map(|error| UserMainHandlerDiagnostic::DeferredWriteFailed { write, error }),
            (Some(sink), UserMainEvent::Restriction(effect)) => {
                let propagation =
                    matches!(&effect, RestrictionEffect::PropagateRestrictions { .. });
                match sink.dispatch_user_restriction_effect(effect.clone()) {
                    Ok(()) => None,
                    // Unlike the AppOps remote-call Runnable, propagateUserRestrictionsLR has
                    // no catch boundary. Do not keep system_server running after silently losing
                    // a restriction, listener, or broadcast effect on its main Looper.
                    Err(error) if propagation => {
                        panic!("User restriction propagation failed: {error}")
                    }
                    Err(error) => {
                        Some(UserMainHandlerDiagnostic::RestrictionEffectFailed { effect, error })
                    }
                }
            }
            (Some(sink), UserMainEvent::ReapplyRunningUserRestrictions) => sink
                .reapply_restrictions_for_running_users()
                .err()
                .map(
                    |error| UserMainHandlerDiagnostic::RunningUserRestrictionReapplyFailed {
                        error,
                    },
                ),
            (Some(_), UserMainEvent::Visibility { listener, user_id, visible }) => {
                if let Err(error) = listener.on_user_visibility_changed(user_id, visible) {
                    // The original posted Runnable has no catch boundary on this main Looper.
                    panic!("User visibility listener failed: {error}");
                }
                None
            }
        };
        let mut state = lock_unpoisoned(&shared.state);
        state.dispatched_events = state.dispatched_events.wrapping_add(1);
        if let Some(diagnostic) = diagnostic {
            state.diagnostics.push(diagnostic);
        }
    }
}

fn write_message_key(write: &DeferredUserWrite) -> (i32, Option<u64>) {
    match write {
        DeferredUserWrite::User(user_id) => (WRITE_USER_MSG, Some(*user_id as u32 as u64)),
        DeferredUserWrite::UserList => (WRITE_USER_LIST_MSG, None),
    }
}

fn map_handler_error(_: HandlerError) -> UserMainHandlerError {
    UserMainHandlerError::QueueClosed
}

#[cfg(test)]
fn map_looper_error(error: LooperError) -> UserMainHandlerError {
    match error {
        LooperError::WrongThread => UserMainHandlerError::WrongThread,
        _ => UserMainHandlerError::PollFailed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_user_state::RestrictionSet;

    #[derive(Default)]
    struct RecordingSink {
        events: Mutex<Vec<String>>,
    }

    impl UserMainHandlerSink for RecordingSink {
        fn flush_deferred_user_write(&self, write: DeferredUserWrite) -> Result<(), String> {
            lock_unpoisoned(&self.events).push(format!("write:{write:?}"));
            Ok(())
        }

        fn dispatch_user_restriction_effect(
            &self,
            effect: RestrictionEffect,
        ) -> Result<(), String> {
            let label = match effect {
                RestrictionEffect::SetAppOpsUserRestrictions { .. } => "appops",
                RestrictionEffect::PropagateRestrictions { .. } => "apply-notify-broadcast",
            };
            lock_unpoisoned(&self.events).push(label.into());
            Ok(())
        }

        fn reapply_restrictions_for_running_users(&self) -> Result<(), String> {
            lock_unpoisoned(&self.events).push("reapply-running-users".into());
            Ok(())
        }
    }

    fn queue() -> (UserMainHandlerQueue, Arc<RecordingSink>) {
        let sink = Arc::new(RecordingSink::default());
        let trait_sink: Arc<dyn UserMainHandlerSink> = sink.clone();
        (
            UserMainHandlerQueue::attach_current_thread(trait_sink).unwrap(),
            sink,
        )
    }

    #[test]
    fn restriction_callbacks_keep_appops_apply_notify_main_queue_order() {
        let (queue, sink) = queue();
        let current = RestrictionSet::from(["no_camera".into()]);
        queue
            .handle()
            .enqueue_restriction_transition(RestrictionTransition {
                changed: true,
                deferred_write: Some(DeferredUserWrite::User(0)),
                main_handler_effects: vec![
                    RestrictionEffect::SetAppOpsUserRestrictions {
                        user_id: 0,
                        effective: current.clone(),
                    },
                    RestrictionEffect::PropagateRestrictions {
                        user_id: 0,
                        current,
                        previous: RestrictionSet::new(),
                    },
                ],
            })
            .unwrap();
        assert_eq!(queue.dispatch_ready().unwrap(), 2);
        assert_eq!(
            *lock_unpoisoned(&sink.events),
            vec!["appops", "apply-notify-broadcast"]
        );
    }

    #[test]
    fn duplicate_user_and_list_writes_collapse_on_one_handler_identity() {
        let (queue, sink) = queue();
        let handle = queue.handle();
        handle
            .schedule_write_now_for_test(DeferredUserWrite::User(130))
            .unwrap();
        handle
            .schedule_write_now_for_test(DeferredUserWrite::User(130))
            .unwrap();
        handle
            .schedule_write_now_for_test(DeferredUserWrite::UserList)
            .unwrap();
        handle
            .schedule_write_now_for_test(DeferredUserWrite::UserList)
            .unwrap();
        assert_eq!(queue.dispatch_ready().unwrap(), 2);
        assert_eq!(lock_unpoisoned(&sink.events).len(), 2);
    }

    #[test]
    fn shutdown_removes_only_user_callbacks_and_rejects_new_work() {
        let (queue, _) = queue();
        let handle = queue.handle();
        handle
            .schedule_write_now_for_test(DeferredUserWrite::User(0))
            .unwrap();
        queue.shutdown();
        assert_eq!(queue.dispatch_ready().unwrap(), 0);
        assert_eq!(
            handle.schedule_write(DeferredUserWrite::UserList),
            Err(UserMainHandlerError::QueueClosed)
        );
    }
}
