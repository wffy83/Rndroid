// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AlarmHandler messages on the original onStart Looper, using the shared queue owner.

use crate::native_alarm::{AlarmError, NativeAlarmManagerService};
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError, Looper, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use std::sync::Arc;

pub(crate) const ALARM_EVENT: i32 = 1;
pub(crate) const SEND_NEXT_ALARM_CLOCK_CHANGED: i32 = 2;
pub(crate) const LISTENER_TIMEOUT: i32 = 3;
pub(crate) const REPORT_ALARMS_ACTIVE: i32 = 4;
pub(crate) const CHARGING_STATUS_CHANGED: i32 = 6;
pub(crate) const REMOVE_FOR_CANCELED: i32 = 7;
pub(crate) const REMOVE_EXACT_ALARMS: i32 = 8;
pub(crate) const REFRESH_EXACT_ALARM_CANDIDATES: i32 = 11;
pub(crate) const CHECK_EXACT_ALARM_PERMISSION_ON_UPDATE: i32 = 13;
pub(crate) const REMOVE_EXACT_LISTENER_ALARMS_ON_CACHED: i32 = 15;

pub(crate) enum AlarmMessage {
    AlarmEvent,
    SendNextAlarmClockChanged,
    ListenerTimeout(binder::SpIBinder),
    ReportAlarmsActive(bool),
    ChargingStatusChanged(bool),
    RemoveCanceled(Option<native_framework::native_pending_intent_client::NativePendingIntent>),
    RemoveExactAlarms(i32, Option<String>),
    RefreshExactAlarmCandidates,
    CheckExactAlarmPermissionOnUpdate(i32, String),
    RemoveCachedListeners(i32),
    StandbyChanged(i32, String),
    TemporaryQuotaChanged(i32, String),
    DenyListChanged(Vec<String>, bool),
}

struct PendingMessage {
    owner: Arc<NativeAlarmManagerService>,
    message: AlarmMessage,
}
struct Dispatch;
impl TypedEventDispatcher<PendingMessage> for Dispatch {
    fn dispatch(&self, _: PendingMessage) { unreachable!("use fallible Alarm dispatch") }
    fn try_dispatch(&self, pending: PendingMessage) -> Result<(), CallbackFailure> {
        pending.owner.handle_alarm_message(pending.message).map_err(AlarmError::into_callback_failure)
    }
}

struct TickCallback {
    owner: Arc<NativeAlarmManagerService>,
    completion: Option<(binder::SpIBinder,
        binder::Strong<dyn native_alarm_listener_aidl::aidl::android::app::IAlarmCompleteListener::IAlarmCompleteListener>)>,
}
struct TickDispatch;
impl TypedEventDispatcher<TickCallback> for TickDispatch {
    fn dispatch(&self, _: TickCallback) { unreachable!("use fallible tick callback") }
    fn try_dispatch(&self, pending: TickCallback) -> Result<(), CallbackFailure> {
        // Original Runnable: send first; no finally completion if send throws.
        pending.owner.send_time_tick_broadcast().map_err(CallbackFailure::new)?;
        let Some((listener, completion)) = pending.completion else { return Ok(()); };
        match completion.r#alarmComplete(Some(&listener)) {
            Ok(()) => Ok(()),
            // Java catches only RemoteException, not a local runtime failure.
            Err(error) if error.exception_code() == binder::ExceptionCode::TRANSACTION_FAILED => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}

struct UserStartingCallback {
    owner: Arc<NativeAlarmManagerService>,
    user_id: i32,
}
struct UserStartingDispatch;
impl TypedEventDispatcher<UserStartingCallback> for UserStartingDispatch {
    fn dispatch(&self, _: UserStartingCallback) { unreachable!("use fallible Alarm dispatch") }
    fn try_dispatch(&self, pending: UserStartingCallback) -> Result<(), CallbackFailure> {
        pending.owner.initialize_user_exact_alarm_modes(pending.user_id)
            .map_err(CallbackFailure::new)
    }
}

pub(crate) struct AlarmHandler {
    target: TypedHandler<PendingMessage>,
    tick_callback: TypedHandler<TickCallback>,
    user_starting_callback: TypedHandler<UserStartingCallback>,
}
impl AlarmHandler {
    pub(crate) fn new() -> Result<Self, AlarmError> {
        let queue = Looper::current_queue().ok_or_else(|| AlarmError::IllegalState(
            "Can't create AlarmHandler on a thread without a prepared Looper".to_owned()))?;
        let handler = queue.create_handler(false, false);
        Ok(Self { target: handler.typed(Arc::new(Dispatch)),
            tick_callback: handler.typed(Arc::new(TickDispatch)),
            user_starting_callback: handler.typed(Arc::new(UserStartingDispatch)) })
    }
    pub(crate) fn handler(&self) -> &Handler { self.target.handler() }

    pub(crate) fn post_time_tick(&self, owner: Arc<NativeAlarmManagerService>,
        completion: Option<(binder::SpIBinder,
            binder::Strong<dyn native_alarm_listener_aidl::aidl::android::app::IAlarmCompleteListener::IAlarmCompleteListener>)>,
    ) -> Result<(), AlarmError> {
        // Same Handler identity/queue, what=0, fresh Runnable identity, synchronous barrier
        // behavior and captured Binder WorkSource. Cancellation/quit releases both capabilities.
        match self.tick_callback.send(TickCallback { owner, completion },
            MessageOptions { callback_token: Some(CallbackToken::new()), ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // original ignores post(false)
            Err(error) => Err(AlarmError::Delivery(error.to_string())),
        }
    }

    pub(crate) fn post_user_starting(&self, owner: Arc<NativeAlarmManagerService>, user_id: i32)
        -> Result<(), AlarmError> {
        // SystemService.onUserStarting posts a Runnable on the original AlarmHandler: what=0,
        // no coalescing, and false from a quitting queue is ignored by the caller.
        match self.user_starting_callback.send(UserStartingCallback { owner, user_id },
            MessageOptions { callback_token: Some(CallbackToken::new()), ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(AlarmError::Delivery(error.to_string())),
        }
    }

    pub(crate) fn send(&self, owner: Arc<NativeAlarmManagerService>, message: AlarmMessage,
        delay_millis: i64) -> Result<(), AlarmError>
    {
        let (what, key) = match &message {
            AlarmMessage::AlarmEvent => (ALARM_EVENT, None),
            AlarmMessage::SendNextAlarmClockChanged => (SEND_NEXT_ALARM_CLOCK_CHANGED, None),
            AlarmMessage::ListenerTimeout(who) =>
                (LISTENER_TIMEOUT, Some(native_framework::native_binder_death::object_identity(who))),
            AlarmMessage::ReportAlarmsActive(_) => (REPORT_ALARMS_ACTIVE, None),
            AlarmMessage::ChargingStatusChanged(_) => (CHARGING_STATUS_CHANGED, None),
            AlarmMessage::RefreshExactAlarmCandidates => (REFRESH_EXACT_ALARM_CANDIDATES, None),
            AlarmMessage::CheckExactAlarmPermissionOnUpdate(_, _) => (CHECK_EXACT_ALARM_PERMISSION_ON_UPDATE, None),
            AlarmMessage::RemoveCanceled(_) => (REMOVE_FOR_CANCELED, None),
            AlarmMessage::RemoveExactAlarms(_, _) => (REMOVE_EXACT_ALARMS, None),
            AlarmMessage::RemoveCachedListeners(uid) =>
                (REMOVE_EXACT_LISTENER_ALARMS_ON_CACHED, Some(*uid as u32 as u64)),
            AlarmMessage::StandbyChanged(_, _) => (5, None),
            AlarmMessage::TemporaryQuotaChanged(_, _) => (14, None),
            AlarmMessage::DenyListChanged(_, added) => (if *added { 9 } else { 10 }, None),
        };
        // The payload retains the real Binder for the entire lifetime of its identity key.
        let result = self.target.send_delayed(PendingMessage { owner, message },
            delay_millis.max(0) as u64,
            MessageOptions { what, object_equality_key: key, ..Default::default() });
        match result {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // original ignored send(false)
            Err(error) => Err(AlarmError::Delivery(error.to_string())),
        }
    }
    pub(crate) fn cancel_listener_timeout(&self, who: &binder::SpIBinder)
        -> Result<(), AlarmError>
    {
        // Only Binder objects occur in message 3; Binder equality is reference identity.
        self.handler().remove_equal_messages(LISTENER_TIMEOUT,
            Some(native_framework::native_binder_death::object_identity(who)))
            .map(|_| ()).map_err(|error| AlarmError::Delivery(error.to_string()))
    }
    pub(crate) fn schedule_next_alarm_clock_changed(&self,
        owner: Arc<NativeAlarmManagerService>) -> Result<(), AlarmError> {
        // updateNextAlarmInfoForUserLocked removes the previous message before each empty
        // message 2. The original caller holds mLock, and ignores sendEmptyMessage(false).
        self.handler().remove_equal_messages(SEND_NEXT_ALARM_CLOCK_CHANGED, None)
            .map_err(|error| AlarmError::Delivery(error.to_string()))?;
        self.send(owner, AlarmMessage::SendNextAlarmClockChanged, 0)
    }
    pub(crate) fn set_alarm_event(&self, owner: Arc<NativeAlarmManagerService>, when: i64)
        -> Result<(), AlarmError>
    {
        self.handler().remove_equal_messages(ALARM_EVENT, None)
            .map_err(|error| AlarmError::Delivery(error.to_string()))?;
        // setLocked passes the supplied deadline to Handler verbatim; do not convert clock domains.
        match self.target.send_at_time(PendingMessage { owner, message: AlarmMessage::AlarmEvent },
            when.max(0) as u64, MessageOptions { what: ALARM_EVENT, ..Default::default() })
        {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(AlarmError::Delivery(error.to_string())),
        }
    }
    pub(crate) fn has_cached_removal(&self, uid: i32) -> bool {
        self.handler().has_equal_messages(REMOVE_EXACT_LISTENER_ALARMS_ON_CACHED,
            Some(uid as u32 as u64))
    }
    pub(crate) fn charging_changed(&self, owner: Arc<NativeAlarmManagerService>, charging: bool)
        -> Result<(), AlarmError> {
        self.handler().remove_equal_messages(CHARGING_STATUS_CHANGED, None)
            .map_err(|error| AlarmError::Delivery(error.to_string()))?;
        self.send(owner, AlarmMessage::ChargingStatusChanged(charging), 0)
    }
    pub(crate) fn cancel_cached_removal(&self, uid: i32) -> Result<(), AlarmError> {
        self.handler().remove_equal_messages(REMOVE_EXACT_LISTENER_ALARMS_ON_CACHED,
            Some(uid as u32 as u64)).map(|_| ())
            .map_err(|error| AlarmError::Delivery(error.to_string()))
    }
}
