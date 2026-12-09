// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original TimerTrigger: opportunistic callbacks on Context's existing main Handler.
use crate::power_stats_service::{logger::{PowerStatsLogger, HIGH_FREQUENCY, LOW_FREQUENCY}, Result};
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError,
    MessageOptions, TypedEventDispatcher, TypedHandler};
use std::sync::Arc;

// TimerTrigger.java's constants, not the obsolete "60 second" class comment.
const LOW_PERIOD_MS: u64 = 60 * 60 * 1000;
const HIGH_PERIOD_MS: u64 = 2 * 60 * 1000;

#[derive(Clone, Copy)]
enum Frequency { Low, High }

/// Retained by PowerStatsService, as is the original mTimerTrigger. Dropping this handle does
/// not cancel queued callbacks: each queued Runnable also retains its enclosing trigger.
pub struct TimerTrigger {
    _state: Arc<State>,
}
struct State {
    events: TypedHandler<Tick>,
    logger: Arc<PowerStatsLogger>,
    low_callback: CallbackToken,
    high_callback: CallbackToken,
}
struct Tick {
    state: Arc<State>,
    frequency: Frequency,
}
struct Dispatcher;
impl TypedEventDispatcher<Tick> for Dispatcher {
    fn dispatch(&self, _: Tick) {
        unreachable!("PowerStats uses fallible Handler dispatch")
    }
    fn try_dispatch(&self, tick: Tick) -> std::result::Result<(), CallbackFailure> {
        tick.state.run(tick.frequency).map_err(CallbackFailure::from_boxed)
    }
}
impl State {
    fn run(self: &Arc<Self>, frequency: Frequency) -> Result<()> {
        let (period, callback, what) = match frequency {
            Frequency::Low => (LOW_PERIOD_MS, self.low_callback, LOW_FREQUENCY),
            Frequency::High => (HIGH_PERIOD_MS, self.high_callback, HIGH_FREQUENCY),
        };
        // postDelayed retains the same Runnable identity and computes the deadline using the
        // shared queue's uptime. Repost BEFORE sending to the separate Logger Handler; even a
        // later Logger failure leaves this pending callback, just as in the original Runnable.
        let tick = Tick { state: self.clone(), frequency };
        match self.events.send_delayed(tick, period, MessageOptions {
            callback_token: Some(callback), ..MessageOptions::default()
        }) {
            // Handler.postDelayed(false) is ignored in TimerTrigger.java.
            Ok(()) | Err(HandlerError::QueueClosed) => {}
            Err(error) => return Err(error.into()),
        }
        self.logger.log_power_stats_data(what)
    }
}
impl TimerTrigger {
    /// `main_handler` must be the original Context.getMainThreadHandler(), not a new Handler
    /// on that Looper, Logger's Handler, an Executor, or a timer-specific thread.
    pub fn new(main_handler: &Handler, logger: Arc<PowerStatsLogger>, enabled: bool) -> Result<Self> {
        let state = Arc::new(State {
            events: main_handler.typed(Arc::new(Dispatcher)),
            logger,
            low_callback: CallbackToken::new(),
            high_callback: CallbackToken::new(),
        });
        if enabled {
            // These are direct Runnable.run calls on the constructor's thread, NOT posts.
            state.run(Frequency::Low)?;
            state.run(Frequency::High)?;
        }
        // Dispatcher has no back-reference to State. Only actual queued Tick payloads retain
        // it; rejection, dispatch and queue disposal release those references in shared Runtime.
        Ok(Self { _state: state })
    }
}
