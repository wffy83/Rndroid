// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original service-owned stats logger. The caller's same Handler consumes ON/OFF callbacks
//! and the throttled report queue; there is no extra Handler, timer, thread or stats authority.
use crate::native_vibration::vibration_stats::StatsInfo;
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler, uptime_millis};
use native_monitor_client::Monitor;
use std::{collections::VecDeque, sync::{Arc, Mutex}};

enum Event { On { uid: i32, duration: i64 }, Off { uid: i32 }, Consume(Arc<Inner>) }
extern "C" { fn native_vibrator_stats_write_state(uid: i32, on: bool, duration: i64); }
struct Dispatcher;
impl TypedEventDispatcher<Event> for Dispatcher {
    fn dispatch(&self, _: Event) { unreachable!("shared Handler invokes try_dispatch") }
    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        match event {
            Event::On { uid, duration } => unsafe { native_vibrator_stats_write_state(uid, true, duration); },
            Event::Off { uid } => unsafe { native_vibrator_stats_write_state(uid, false, 0); },
            Event::Consume(logger) => match logger.consume() {
                Ok(()) => {},
                Err(HandlerError::CallbackFailed(error)) => return Err(error),
                // consume's posts handle original post=false; enqueue cannot return the
                // removeCallbacks(null)-on-shared-Handler error.
                Err(_) => unreachable!("post result was already classified"),
            },
        }
        Ok(())
    }
}
struct QueueFields { last_report_uptime: i64, queue: VecDeque<Arc<StatsInfo>> }
struct Inner {
    lock: Monitor,
    handler: TypedHandler<Event>,
    report_interval_ms: i64,
    report_queue_max_size: i64,
    consume_report_callback: CallbackToken,
    fields: Mutex<QueueFields>,
}
/// Pending consume callbacks retain the same logger without a permanent Arc cycle. ON/OFF
/// lambdas retain only primitive arguments. Every report flush uses the original same Runnable
/// identity, independent of Rust's reference carrier for that pending callback.
pub struct VibratorFrameworkStatsLogger(Arc<Inner>);
impl VibratorFrameworkStatsLogger {
    pub fn new(handler: &Handler) -> Self { Self::with_limits(handler, 10, 300) }
    pub fn with_limits(handler: &Handler, interval_ms: i32, queue_max_size: i32) -> Self {
        let lock = Monitor::new();
        let consume_report_callback = CallbackToken::new();
        Self(Arc::new(Inner { lock, handler: handler.typed(Arc::new(Dispatcher)),
            report_interval_ms: i64::from(interval_ms), report_queue_max_size: i64::from(queue_max_size),
            consume_report_callback,
            fields: Mutex::new(QueueFields { last_report_uptime: 0, queue: VecDeque::new() }) }))
    }
    pub fn write_vibrator_state_on_async(&self, uid: i32, duration: i64) -> Result<(), HandlerError> {
        // Service noteVibratorOn owns duration filtering, not this logger.
        accepted(self.0.handler.send(Event::On { uid, duration }, MessageOptions {
            callback_token: Some(CallbackToken::new()), ..MessageOptions::default()
        }))
    }
    pub fn write_vibrator_state_off_async(&self, uid: i32) -> Result<(), HandlerError> {
        accepted(self.0.handler.send(Event::Off { uid }, MessageOptions {
            callback_token: Some(CallbackToken::new()), ..MessageOptions::default()
        }))
    }
    pub fn write_vibration_reported_async(&self, metrics: Arc<StatsInfo>) -> Result<(), HandlerError> {
        let queue_size;
        let schedule_delay;
        {
            let _guard = self.0.lock.enter();
            let next_uptime;
            {
                let mut fields = self.0.fields.lock().expect("report queue fields");
                queue_size = fields.queue.len() as i32;
                if i64::from(queue_size) < self.0.report_queue_max_size { fields.queue.push_back(metrics); }
                next_uptime = fields.last_report_uptime.wrapping_add(self.0.report_interval_ms);
            }
            schedule_delay = next_uptime.wrapping_sub(uptime_millis() as i64).max(0);
        }
        if queue_size.wrapping_add(1) == 200 {
            warning(" Approaching vibration metrics queue limit, events might be dropped.");
        }
        // Original decision uses queue size BEFORE offer, even with a non-positive test limit.
        if queue_size == 0 { self.0.post_consume(schedule_delay)?; }
        Ok(())
    }
}
impl Inner {
    fn post_consume(self: &Arc<Self>, delay: i64) -> Result<(), HandlerError> {
        accepted(self.handler.send_delayed(Event::Consume(self.clone()), delay.max(0) as u64,
            MessageOptions { callback_token: Some(self.consume_report_callback), ..MessageOptions::default() }))
    }
    fn consume(self: &Arc<Self>) -> Result<(), HandlerError> {
        let stats;
        let needs_scheduling;
        {
            let _guard = self.lock.enter();
            {
                let mut fields = self.fields.lock().expect("report queue fields");
                stats = fields.queue.pop_front();
                needs_scheduling = !fields.queue.is_empty();
            }
            if stats.is_some() {
                let now = uptime_millis() as i64;
                self.fields.lock().expect("report queue fields").last_report_uptime = now;
            }
        }
        if let Some(stats) = &stats { stats.write_vibration_reported(); }
        else { warning("Unexpected vibration metric flush with empty queue. Ignoring."); }
        if needs_scheduling { self.post_consume(self.report_interval_ms)?; }
        Ok(())
    }
}
fn accepted(result: Result<(), HandlerError>) -> Result<(), HandlerError> {
    match result { Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), Err(error) => Err(error) }
}
fn warning(message: &str) {
    native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "VibratorFrameworkStatsLogger", message);
}
