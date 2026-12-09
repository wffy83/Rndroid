// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ImeTrackerService, its same-instance monitor, History and timeout Handler.
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{BinderFeatures, Interface, SpIBinder, Strong};
use native_framework::native_ime_tracker_interface::{BnImeTracker, IImeTracker};
use native_framework::native_ime_tracker_token::Token;
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime;
use native_handler_runtime::{CallbackFailure, Handler, Looper, MessageQueue};
use std::{collections::VecDeque, sync::{Arc, Mutex, atomic::{AtomicI32, Ordering}}};

// History.Entry's original class field, not a counter for each service.
static SEQUENCE: AtomicI32 = AtomicI32::new(0);
#[allow(dead_code)]
struct Entry {
    sequence: i32, tag: Option<Vec<u16>>, uid: i32, kind: i32, status: i32,
    origin: i32, reason: i32, phase: i32, start_time: i64, duration: i64,
    request_window_name: Vec<u16>,
}
struct History {
    live_entries: Vec<(binder::WpIBinder, Entry)>,
    entries: VecDeque<Entry>,
}
impl History {
    // WeakHashMap expunges collected keys at its ordinary accesses. The removed
    // values leave the short storage guard before their final release.
    fn expunge(&mut self) -> (Vec<(binder::WpIBinder, Entry)>, Vec<SpIBinder>) {
        let mut retired = Vec::new();
        let mut rooted = Vec::new();
        let mut index = 0;
        while index < self.live_entries.len() {
            match self.live_entries[index].0.promote() {
                None => retired.push(self.live_entries.remove(index)),
                Some(binder) => { rooted.push(binder); index += 1; },
            }
        }
        (retired, rooted)
    }
}
pub(super) struct ImeTrackerService {
    handler: Handler,
    monitor: parking_lot::ReentrantMutex<()>,
    history: Mutex<History>,
}
pub(super) struct ImeTracker {
    // Retains the same original tracker service allocation, independent of
    // calls through its published Binder; this is an ownership field.
    #[allow(dead_code)]
    pub(super) owner: Arc<ImeTrackerService>,
    pub(super) binder: Strong<dyn IImeTracker>,
}
impl ImeTracker {
    pub(super) fn new() -> Result<Self, CallbackFailure> {
        // Original History initialization is before Handler(looper,null,true).
        let history = Mutex::new(History { live_entries: Vec::new(), entries: VecDeque::with_capacity(100) });
        let main = Looper::main_queue().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        Self::on_queue(history, main)
    }
    fn on_queue(history: Mutex<History>, queue: MessageQueue) -> Result<Self, CallbackFailure> {
        let owner = Arc::new(ImeTrackerService { handler: queue.create_handler(true, false),
            monitor: parking_lot::ReentrantMutex::new(()), history });
        let binder = BnImeTracker::new_binder(TrackerBinder(owner.clone()), BinderFeatures::default());
        Ok(Self { owner, binder })
    }
}

struct Timeout { service: Arc<ImeTrackerService>, token: Arc<Token> }
impl native_handler_runtime::TypedEventDispatcher<()> for Timeout {
    fn dispatch(&self, _: ()) { unreachable!("original failure-returning Runnable") }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        let _monitor = self.service.monitor.lock();
        self.service.set_finished(Some(self.token.as_ref()), 5, 0)
    }
}
impl ImeTrackerService {
    fn request(self: &Arc<Self>, tag: Option<&[u16]>, uid: i32, kind: i32, origin: i32, reason: i32)
        -> Result<Arc<Token>, CallbackFailure> {
        let _monitor = self.monitor.lock();
        let mut binder = native_framework::native_framework_binder_client::new_binder_token()
            .map_err(|status| native_binder_failure_sdk::status_to_callback_failure(status.into()))?;
        let token = Token::new(Some(binder.clone()), tag.map(<[u16]>::to_vec));
        // Field initializers run before Entry's constructor assignments.
        let sequence = SEQUENCE.fetch_add(1, Ordering::SeqCst);
        let start_time = native_system_time::current_time_millis();
        let entry = Entry { sequence, tag: tag.map(<[u16]>::to_vec), uid, kind, status: 1,
            origin, reason, phase: 0, start_time, duration: 0,
            request_window_name: "not set".to_utf16_vec() };
        let retired = {
            let mut history = self.history.lock().unwrap_or_else(|e| e.into_inner());
            let retired = history.expunge();
            history.live_entries.push((binder.downgrade(), entry));
            retired
        };
        drop(retired);
        // A fresh Runnable owns the same service/token until dispatch or recycle.
        // Normal completion never removes this original unconditional timeout.
        match self.handler.typed(Arc::new(Timeout { service: self.clone(), token: token.clone() }))
            .send_delayed((), 10_000, native_handler_runtime::MessageOptions {
                callback_token: Some(native_handler_runtime::CallbackToken::new()),
                ..native_handler_runtime::MessageOptions::default()
            }) {
            Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(token),
            Err(native_handler_runtime::HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn progress(&self, binder: Option<&SpIBinder>, phase: i32) {
        let _monitor = self.monitor.lock();
        let key = binder.map(|binder| binder.clone().downgrade());
        let retired = {
            let mut history = self.history.lock().unwrap_or_else(|e| e.into_inner());
            let retired = history.expunge();
            if let Some(key) = key.as_ref() {
                if let Some((_, entry)) = history.live_entries.iter_mut()
                    .find(|(entry_key, _)| entry_key == key) { entry.phase = phase; }
            }
            retired
        };
        drop(retired);
    }
    // Caller retains the original service monitor across the whole operation.
    fn set_finished(&self, token: Option<&Token>, status: i32, phase: i32)
        -> Result<(), CallbackFailure> {
        let token = token.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut binder = token.binder();
        let key = binder.as_mut().map(SpIBinder::downgrade);
        let (entry, retired) = {
            let mut history = self.history.lock().unwrap_or_else(|e| e.into_inner());
            let retired = history.expunge();
            let index = key.as_ref().and_then(|key| history.live_entries.iter()
                .position(|(entry_key, _)| entry_key == key));
            let entry = index.map(|index| history.live_entries.remove(index).1);
            (entry, retired)
        };
        drop(retired);
        let Some(mut entry) = entry else {
            if status != 5 {
                log_token(token, &format!(": setFinished on previously finished token at {} with {}",
                    native_framework::native_ime_tracker::phase_to_string(phase), status_to_string(status)));
            }
            return Ok(());
        };
        entry.duration = native_system_time::current_time_millis().wrapping_sub(entry.start_time);
        entry.status = status;
        if phase != 0 { entry.phase = phase; }
        if status == 5 {
            log_token(token, &format!(": setFinished at {} with {}",
                native_framework::native_ime_tracker::phase_to_string(entry.phase), status_to_string(status)));
        }
        let fields = (entry.uid, entry.duration, entry.kind, entry.status, entry.reason, entry.origin, entry.phase);
        let retired = {
            let mut history = self.history.lock().unwrap_or_else(|e| e.into_inner());
            let mut retired = Vec::new();
            while history.entries.len() >= 100 { retired.push(history.entries.pop_front().unwrap()); }
            history.entries.push_back(entry);
            retired
        };
        drop(retired);
        native_framework::native_framework_stats_log_job_client::ime_request_finished(
            fields.0, fields.1, fields.2, fields.3, fields.4, fields.5, fields.6);
        Ok(())
    }
}
fn status_to_string(status: i32) -> String {
    match status { 0 => "STATUS_NOT_SET", 1 => "STATUS_RUN", 2 => "STATUS_CANCEL",
        3 => "STATUS_FAIL", 4 => "STATUS_SUCCESS", 5 => "STATUS_TIMEOUT",
        _ => return format!("STATUS_{status}"), }.to_owned()
}
fn log_token(token: &Token, suffix: &str) {
    let mut message = token.tag().map_or_else(|| "null".to_utf16_vec(), <[u16]>::to_vec);
    message.extend(suffix.encode_utf16());
    native_framework::native_log_println::println(4, &"ImeTracker".to_utf16_vec(), &message);
}
struct TrackerBinder(Arc<ImeTrackerService>);
impl Interface for TrackerBinder {}
impl IImeTracker for TrackerBinder {
    fn on_request_show(&self, tag: Option<&[u16]>, uid: i32, origin: i32, reason: i32)
        -> Result<Option<Arc<Token>>, CallbackFailure> { self.0.request(tag, uid, 1, origin, reason).map(Some) }
    fn on_request_hide(&self, tag: Option<&[u16]>, uid: i32, origin: i32, reason: i32)
        -> Result<Option<Arc<Token>>, CallbackFailure> { self.0.request(tag, uid, 2, origin, reason).map(Some) }
    fn on_progress(&self, token: Option<SpIBinder>, phase: i32)
        -> Result<(), CallbackFailure> { self.0.progress(token.as_ref(), phase); Ok(()) }
    fn on_failed(&self, token: Option<&Token>, phase: i32)
        -> Result<(), CallbackFailure> { let _monitor = self.0.monitor.lock(); self.0.set_finished(token, 3, phase) }
    fn on_cancelled(&self, token: Option<&Token>, phase: i32)
        -> Result<(), CallbackFailure> { let _monitor = self.0.monitor.lock(); self.0.set_finished(token, 2, phase) }
    fn on_shown(&self, token: Option<&Token>)
        -> Result<(), CallbackFailure> { let _monitor = self.0.monitor.lock(); self.0.set_finished(token, 4, 0) }
    fn on_hidden(&self, token: Option<&Token>)
        -> Result<(), CallbackFailure> { let _monitor = self.0.monitor.lock(); self.0.set_finished(token, 4, 0) }
}
