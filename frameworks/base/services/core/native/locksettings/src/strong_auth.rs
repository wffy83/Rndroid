// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LockSettingsStrongAuth registration/basic flags on the original main Looper, plus the
//! original SynchronizedStrongAuthTracker subclass. Alarm/unlock scheduling is not exposed yet.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::ExceptionCode;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextAlarmManager};
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError, Looper, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_framework::native_lock_pattern_utils::{default_strong_auth_flags, BaseStrongAuthState,
    StrongAuthTrackerCallback, StrongAuthChangeHandler, StrongAuthTracker,
    TrackerConstructionError};
use native_monitor_client::Monitor;
use native_framework::native_remote_callback_list::RemoteCallbackList;
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};

/// Failures retain the actual dependency category; no default false/readiness fallback.
#[derive(Debug)]
pub enum StrongAuthError {
    /// Actual Context Resources failure (current Context error boundary is still textual).
    Resources(String),
    /// Actual AlarmManager lookup Binder failure.
    Context(binder::Status),
    /// Original required Looper is absent.
    MissingMainLooper,
    /// Original Framework tracker construction failure.
    Tracker(TrackerConstructionError),
    /// Original RemoteCallbackList rejects invalid broadcast state; not an I/O error.
    InvalidCallbackListState(String),
    /// Original require/noLongerRequire rejects negative users except USER_ALL.
    InvalidUser,
    /// Shared Handler failure, distinct from its ignored enqueue=false result.
    Handler(HandlerError),
}
impl std::fmt::Display for StrongAuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Resources(e) => f.write_str(e), Self::Context(e) => e.fmt(f),
            Self::MissingMainLooper => f.write_str("LockSettingsStrongAuth requires the main Looper"),
            Self::Tracker(e) => e.fmt(f),
            Self::InvalidCallbackListState(e) => f.write_str(e),
            Self::InvalidUser => f.write_str("userId must be an explicit user id or USER_ALL"),
            Self::Handler(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for StrongAuthError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Context(e) => Some(e), Self::Tracker(e) => Some(e),
            Self::Handler(e) => Some(e), _ => None }
    }
}

struct LockedStrongChange(Arc<Monitor>);
impl StrongAuthChangeHandler for LockedStrongChange {
    fn handle(&self, base: BaseStrongAuthState<'_>, flags: i32, user: i32) {
        let _guard = self.0.enter();
        base.handle_strong_auth_required_changed(flags, user);
    }
}
/// Original subclass monitor is shared by its getter and protected strong-change override.
/// The Framework base owns both state maps, Handler and Binder stub; LSS does not copy them.
pub struct SynchronizedStrongAuthTracker { monitor: Arc<Monitor>, tracker: StrongAuthTracker }
impl SynchronizedStrongAuthTracker {
    /// Original tracker constructor selects Looper.myLooper (not the LSS worker thread).
    pub fn new(context: &NativeApplicationContext) -> Result<Self, StrongAuthError> {
        let monitor = Arc::new(Monitor::new());
        let hook = Box::new(LockedStrongChange(monitor.clone()));
        let tracker = StrongAuthTracker::new(context, Some(hook)).map_err(StrongAuthError::Tracker)?;
        Ok(Self { monitor, tracker })
    }
    /// Same original monitor as handleStrongAuthRequiredChanged; no synchronous owner query.
    pub fn strong_auth_for_user(&self, user: i32) -> i32 {
        let _guard = self.monitor.enter();
        unsafe { self.tracker.strong_auth_for_user(user) }
    }
    /// Original register passes its existing Stub to the StrongAuth Handler queue.
    pub fn register(&self, strong_auth: &LockSettingsStrongAuth) -> Result<(), StrongAuthError> {
        strong_auth.register_tracker(self.tracker.binder())
    }
}

struct State {
    trackers: Arc<RemoteCallbackList>,
    default_flags: i32,
    flags: RefCell<BTreeMap<i32, i32>>,
    biometric: RefCell<BTreeMap<i32, bool>>,
}
// Every operation on the maps executes on StrongAuth's original main Handler; no map reference
// crosses a Binder callback. RemoteCallbackList independently protects membership/death events.
unsafe impl Sync for State {}
enum Event {
    Register(StrongAuthTrackerCallback), Unregister(StrongAuthTrackerCallback),
    Require(i32, i32), NoLongerRequire(i32, i32), RemoveUser(i32),
}
fn callback_result(result: binder::Result<()>, message: &str) -> Result<(), CallbackFailure> {
    match result {
        Ok(()) => Ok(()),
        Err(error) if error.exception_code() == ExceptionCode::TRANSACTION_FAILED => {
            // Original catch is RemoteException only. Full Throwable formatting remains a
            // shared-runtime gap; preserve the current error diagnostic, never invent a stack.
            let message = format!("{message}\n{error}").to_utf16_vec();
            native_framework::native_log_println::println_buffer(3, 6,
                &"LockSettingsStrongAuth".to_utf16_vec(), &message);
            Ok(())
        }
        Err(error) => Err(CallbackFailure::new(error)),
    }
}
impl State {
    fn register(&self, tracker: StrongAuthTrackerCallback) -> Result<(), CallbackFailure> {
        // Original register result is ignored: even after failed death-link, attempt snapshots.
        self.trackers.register(tracker.as_binder()).map_err(CallbackFailure::new)?;
        let mut index = 0;
        loop {
            let entry = self.flags.borrow().iter().nth(index).map(|(k, v)| (*k, *v));
            let (user, flags) = match entry { Some(value) => value, None => break };
            callback_result(tracker.strong_auth_required_changed(flags, user),
                "Exception while adding StrongAuthTracker.")?;
            index += 1;
        }
        let mut index = 0;
        loop {
            let entry = self.biometric.borrow().iter().nth(index).map(|(k, v)| (*k, *v));
            let (user, allowed) = match entry { Some(value) => value, None => break };
            callback_result(tracker.non_strong_biometric_allowed_changed(allowed, user),
                "Exception while adding StrongAuthTracker: IsNonStrongBiometricAllowedChanged.")?;
            index += 1;
        }
        Ok(())
    }
    fn notify(&self, user: i32, flags: Option<i32>) -> Result<(), CallbackFailure> {
        let snapshot = self.trackers.begin_broadcast().map_err(|message|
            CallbackFailure::new(StrongAuthError::InvalidCallbackListState(message)))?;
        for binder in snapshot.callbacks().iter().rev() {
            // Membership originates only from the correctly typed callback API above.
            let tracker = unsafe { StrongAuthTrackerCallback::from_registered_binder(binder.clone()) };
            if let Some(flags) = flags {
                callback_result(tracker.strong_auth_required_changed(flags, user),
                    "Exception while notifying StrongAuthTracker.")?;
            } else {
                callback_result(tracker.non_strong_biometric_allowed_changed(true, user),
                    "Exception while notifying StrongAuthTracker: IsNonStrongBiometricAllowedChanged.")?;
            }
        }
        // Drop also finishes on any early callback failure; no callback holds the membership lock.
        snapshot.finish().map_err(|message|
            CallbackFailure::new(StrongAuthError::InvalidCallbackListState(message)))
    }
    fn change_one(&self, reason: i32, user: i32, require: bool) -> Result<(), CallbackFailure> {
        let old = self.flags.borrow().get(&user).copied().unwrap_or(self.default_flags);
        let value = if require { if reason == 0 { 0 } else { old | reason } } else { old & !reason };
        if value != old {
            self.flags.borrow_mut().insert(user, value); // Unlike tracker, owner retains default entries.
            self.notify(user, Some(value))?;
        }
        Ok(())
    }
    fn change(&self, reason: i32, user: i32, require: bool) -> Result<(), CallbackFailure> {
        if user != -1 { return self.change_one(reason, user, require); }
        let mut index = 0;
        loop {
            let user = self.flags.borrow().keys().nth(index).copied();
            let user = match user { Some(user) => user, None => break };
            self.change_one(reason, user, require)?;
            index += 1;
        }
        Ok(())
    }
    fn run(&self, event: Event) -> Result<(), CallbackFailure> {
        match event {
            Event::Register(tracker) => self.register(tracker),
            Event::Unregister(tracker) => {
                self.trackers.unregister(&tracker.as_binder()).map_err(CallbackFailure::new)?;
                Ok(())
            },
            Event::Require(reason, user) => self.change(reason, user, true),
            Event::NoLongerRequire(reason, user) => self.change(reason, user, false),
            Event::RemoveUser(user) => {
                let removed = self.flags.borrow_mut().remove(&user).is_some();
                if removed { self.notify(user, Some(self.default_flags))?; }
                let removed = self.biometric.borrow_mut().remove(&user).is_some();
                if removed { self.notify(user, None)?; }
                Ok(())
            }
        }
    }
}
impl TypedEventDispatcher<Event> for State {
    fn dispatch(&self, event: Event) { self.run(event).expect("StrongAuth dispatch uses try_dispatch"); }
    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> { self.run(event) }
}
/// Original owner with a distinct synchronous Handler on the main queue. No new worker/loop.
pub struct LockSettingsStrongAuth {
    _context: NativeApplicationContext,
    _alarm: Option<NativeContextAlarmManager>,
    handler: TypedHandler<Event>,
}
impl LockSettingsStrongAuth {
    /// Handler field initialization precedes default resource read and exact Context AlarmManager.
    pub fn new(context: &NativeApplicationContext) -> Result<Self, StrongAuthError> {
        let trackers = RemoteCallbackList::new();
        let handler = Looper::main_handler().ok_or(StrongAuthError::MissingMainLooper)?;
        let default_flags = default_strong_auth_flags(context).map_err(StrongAuthError::Resources)?;
        let alarm = context.alarm_manager().map_err(StrongAuthError::Context)?;
        let state = Arc::new(State { trackers, default_flags, flags: RefCell::new(BTreeMap::new()),
            biometric: RefCell::new(BTreeMap::new()) });
        Ok(Self { _context: context.clone(), _alarm: alarm, handler: handler.typed(state) })
    }
    fn send(&self, event: Event, what: i32) -> Result<(), StrongAuthError> {
        match self.handler.send(event, MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(StrongAuthError::Handler(error)),
        }
    }
    /// Queues MSG_REGISTER_TRACKER; does not invoke callbacks synchronously from the constructor.
    pub fn register_tracker(&self, tracker: StrongAuthTrackerCallback) -> Result<(), StrongAuthError> {
        self.send(Event::Register(tracker), 2)
    }
    /// Queues MSG_UNREGISTER_TRACKER with the original callback Binder identity.
    pub fn unregister_tracker(&self, tracker: StrongAuthTrackerCallback) -> Result<(), StrongAuthError> {
        self.send(Event::Unregister(tracker), 3)
    }
    /// USER_ALL updates only already-tracked users, not a UserManager enumeration/default rewrite.
    pub fn require_strong_auth(&self, reason: i32, user: i32) -> Result<(), StrongAuthError> {
        if user < -1 { return Err(StrongAuthError::InvalidUser); }
        self.send(Event::Require(reason, user), 1)
    }
    /// Original bit removal, separately ordered on the same main Handler.
    pub fn no_longer_require_strong_auth(&self, reason: i32, user: i32) -> Result<(), StrongAuthError> {
        if user < -1 { return Err(StrongAuthError::InvalidUser); }
        self.send(Event::NoLongerRequire(reason, user), 6)
    }
    /// Original removal notifies default values for present entries, without inventing users.
    pub fn remove_user(&self, user: i32) -> Result<(), StrongAuthError> {
        self.send(Event::RemoveUser(user), 4)
    }
}
