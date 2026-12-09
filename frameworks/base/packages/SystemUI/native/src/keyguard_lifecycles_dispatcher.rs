// Copyright (C) 2017 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original KeyguardLifecyclesDispatcher's current-thread Handler and message dispatch.
use crate::{screen_lifecycle::ScreenLifecycle, wakefulness_lifecycle::WakefulnessLifecycle};
use binder::Strong;
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_keyguard_client::IKeyguardDrawnCallback;
use std::sync::Arc;

const TRACE_TAG_APP: u64 = 1 << 12;

// Constructor-issued message shapes preserve arg1 and the real nullable obj independently.
// The original handleMessage does not use obj, but Message still retains it until recycling.
enum Event {
    ScreenTurningOn(Option<Strong<dyn IKeyguardDrawnCallback>>),
    ScreenTurnedOn,
    ScreenTurningOff,
    ScreenTurnedOff,
    StartedWakingUp(i32),
    FinishedWakingUp,
    StartedGoingToSleep(i32),
    FinishedGoingToSleep,
}
impl Event {
    fn what(&self) -> i32 {
        match self {
            Self::ScreenTurningOn(_) => 0, Self::ScreenTurnedOn => 1,
            Self::ScreenTurningOff => 2, Self::ScreenTurnedOff => 3,
            Self::StartedWakingUp(_) => 4, Self::FinishedWakingUp => 5,
            Self::StartedGoingToSleep(_) => 6, Self::FinishedGoingToSleep => 7,
        }
    }
}
struct Dispatcher {
    screen: Arc<ScreenLifecycle>,
    wakefulness: Arc<WakefulnessLifecycle>,
}
impl TypedEventDispatcher<Arc<Event>> for Dispatcher {
    fn dispatch(&self, _event: Arc<Event>) { unreachable!("original fallible Handler dispatch"); }
    fn try_dispatch(&self, event: Arc<Event>) -> Result<(), CallbackFailure> {
        // Keep the whole message event, including a drawn-callback obj, through the complete
        // dispatch/failure. It is not a callback invocation or a fabricated drawn signal.
        match &*event {
            Event::ScreenTurningOn(_callback) => {
                native_trace_client::trace_begin(TRACE_TAG_APP,
                    Some("KeyguardLifecyclesDispatcher#SCREEN_TURNING_ON"));
                self.screen.dispatch_screen_turning_on()?;
                // Original normal-only tail. A callback failure does not run traceEnd.
                native_trace_client::trace_end(TRACE_TAG_APP);
                Ok(())
            }
            Event::ScreenTurnedOn => self.screen.dispatch_screen_turned_on(),
            Event::ScreenTurningOff => self.screen.dispatch_screen_turning_off(),
            Event::ScreenTurnedOff => self.screen.dispatch_screen_turned_off(),
            Event::StartedWakingUp(reason) => self.wakefulness.dispatch_started_waking_up(*reason),
            Event::FinishedWakingUp => self.wakefulness.dispatch_finished_waking_up(),
            Event::StartedGoingToSleep(reason) => self.wakefulness.dispatch_started_going_to_sleep(*reason),
            Event::FinishedGoingToSleep => self.wakefulness.dispatch_finished_going_to_sleep(),
        }
    }
}
/// Same SysUIComponent-owned dispatcher. The resident inward edge has no Application root;
/// every escaping queue message obtains the actual constructor-issued root from its caller.
pub struct KeyguardLifecyclesDispatcher { handler: TypedHandler<Arc<Event>> }
impl KeyguardLifecyclesDispatcher {
    pub fn new(screen: Arc<ScreenLifecycle>, wakefulness: Arc<WakefulnessLifecycle>)
        -> Result<Self, CallbackFailure> {
        // Original Handler field initializer calls new Handler() on this thread. No main-
        // Looper substitution, shared-handler reuse or extra thread is introduced.
        let handler = Handler::new_current()?;
        Ok(Self { handler: handler.typed(Arc::new(Dispatcher { screen, wakefulness })) })
    }
    pub fn screen_turning_on(&self, callback: Option<Strong<dyn IKeyguardDrawnCallback>>,
        source: &Reference) -> Result<(), CallbackFailure> {
        self.send(Event::ScreenTurningOn(callback), source)
    }
    pub fn screen_turned_on(&self, source: &Reference) -> Result<(), CallbackFailure> {
        self.send(Event::ScreenTurnedOn, source)
    }
    pub fn screen_turning_off(&self, source: &Reference) -> Result<(), CallbackFailure> {
        self.send(Event::ScreenTurningOff, source)
    }
    pub fn screen_turned_off(&self, source: &Reference) -> Result<(), CallbackFailure> {
        self.send(Event::ScreenTurnedOff, source)
    }
    pub fn started_waking_up(&self, reason: i32, source: &Reference) -> Result<(), CallbackFailure> {
        self.send(Event::StartedWakingUp(reason), source)
    }
    pub fn finished_waking_up(&self, source: &Reference) -> Result<(), CallbackFailure> {
        self.send(Event::FinishedWakingUp, source)
    }
    pub fn started_going_to_sleep(&self, reason: i32, source: &Reference)
        -> Result<(), CallbackFailure> {
        self.send(Event::StartedGoingToSleep(reason), source)
    }
    pub fn finished_going_to_sleep(&self, source: &Reference) -> Result<(), CallbackFailure> {
        self.send(Event::FinishedGoingToSleep, source)
    }
    fn send(&self, event: Event, source: &Reference) -> Result<(), CallbackFailure> {
        let options = MessageOptions { what: event.what(), ..MessageOptions::default() };
        match self.handler.send_message_with_source(Arc::new(event), options, source) {
            // Message.sendToTarget ignores Handler.sendMessage's false result. Runtime retires
            // rejected events under the same outer root, without executing the callback.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(original)) => Err(original),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}
