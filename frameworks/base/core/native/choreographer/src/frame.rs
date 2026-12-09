// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 Choreographer's original Looper-bound frame-message and callback queues.
use super::callback_abi::Callback;
use super::{CallbackAction, Choreographer};
#[cfg(native_framework_libcore)]
use crate::native_animation_utils;
#[cfg(not(native_framework_libcore))]
use native_animation_utils_client as native_animation_utils;
use crate::native_display_event_receiver::{DisplayEventListener, DisplayEventReceiver, FrameRateOverride,
    VsyncEventData};
use native_handler_runtime::{uptime_millis, CallbackFailure, Handler, HandlerError, MessageOptions,
    MessageQueue, TypedEventDispatcher, TypedHandler};
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const CALLBACK_COUNT: usize = 5;
const CALLBACK_COMMIT: usize = 4;
const TAG: &str = "Choreographer";


fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}
fn failure(code: binder::ExceptionCode, message: &str) -> CallbackFailure {
    CallbackFailure::new(binder::Status::new_exception_str(code, Some(message)))
}
// libc::time_t is 32-bit on the product's x86 ABI and 64-bit on x86_64.
#[allow(clippy::useless_conversion)]
fn nano_time() -> i64 {
    let mut value = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // System.nanoTime is CLOCK_MONOTONIC on Android. Failure of this constant clock is fatal,
    // just as a failed VM intrinsic would be; no alternative clock can preserve SF timestamps.
    let status = unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut value) };
    assert_eq!(status, 0, "CLOCK_MONOTONIC unavailable");
    i64::from(value.tv_sec).saturating_mul(1_000_000_000)
        .saturating_add(i64::from(value.tv_nsec))
}
fn async_message(what: i32, callback_identity: Option<usize>) -> MessageOptions {
    MessageOptions { what, object_equality_key: callback_identity.map(|value| value as u64),
        asynchronous: true, ..Default::default() }
}
fn posted(result: Result<(), HandlerError>) -> Result<(), CallbackFailure> {
    match result {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Android callers ignore sendMessage=false.
        Err(HandlerError::CallbackFailed(error)) => Err(error),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}
fn default_vsync_data() -> VsyncEventData {
    let mut data = VsyncEventData { frame_interval: -1, ..Default::default() };
    for timeline in &mut data.frame_timelines {
        timeline.vsync_id = -1;
        timeline.deadline = i64::MAX;
        timeline.expected_presentation_time = i64::MAX;
    }
    data
}
struct AnimationClockUnlock;
impl Drop for AnimationClockUnlock {
    fn drop(&mut self) { native_animation_utils::unlock_animation_clock(); }
}

struct CallbackRecord {
    due_time: i64,
    callback: CallbackAction,
    token: RecordToken,
    // A resident callback may point inward to its enclosing component, while
    // this queued record must retain that same whole component independently.
    // Drop the callable reference before its component/code root, outside mLock.
    _source: Option<native_application_abi::SourceLease>,
}
// Original CallbackRecord.token is an Object. Existing SDK encodings remain
// untouched; a same-Framework Drawable token retains its actual original root.
enum RecordToken {
    Wire(u8),
    Object { identity: usize, source: native_application_abi::SourceLease },
}
#[derive(Clone, Copy)]
enum TokenMatch { Wire(u8), Object(usize) }
impl RecordToken {
    fn matches(&self, token: TokenMatch) -> bool {
        match (self, token) {
            (Self::Wire(left), TokenMatch::Wire(right)) => *left == right,
            (Self::Object { identity, .. }, TokenMatch::Object(right)) => *identity == right,
            _ => false,
        }
    }
}
struct FrameState {
    callbacks: [Vec<CallbackRecord>; CALLBACK_COUNT],
    frame_scheduled: bool,
    callbacks_running: bool,
    last_frame_time: i64,
    last_frame_interval: i64,
    current_frame_time: i64,
    frame_data: VsyncEventData,
    last_vsync_data: VsyncEventData,
    frame_interval: i64,
    fps_divisor: i32,
    pending_vsync: bool,
    pending_timestamp: i64,
    pending_frame: u32,
    pending_data: VsyncEventData,
}
enum FrameMessage {
    DoFrame,
    RunVsync,
    ScheduleVsync,
    ScheduleCallback(usize, Arc<ScheduledCallback>),
}
// Message.obj is the same action, independently of CallbackRecord. Cancelling
// a nonnull token intentionally leaves this delayed message in the original H.
// All three strong obligations last through dispatch/rejection/quit recycling;
// object then its code/source retire before the original inner-H owner.
// Erase only this owner-local lease's structural type, not the allocation or
// lifecycle. Otherwise downstream auto-trait queries expand the inner Handler
// back through its queued message into the same recursive Choreographer graph.
// Rust verifies this bound at the actual issuer; no unsafe Send/Sync promise,
// new owner object, copied state, callback dispatcher or SDK ABI is involved.
trait InnerHandlerOwner: Send + Sync {}
impl InnerHandlerOwner for Choreographer {}

struct ScheduledCallback {
    _callback: CallbackAction,
    _source: Option<native_application_abi::SourceLease>,
    _owner: Arc<dyn InnerHandlerOwner>,
}
struct FrameDispatcher { owner: Weak<FrameRuntime> }
impl TypedEventDispatcher<FrameMessage> for FrameDispatcher {
    fn dispatch(&self, event: FrameMessage) {
        self.try_dispatch(event).expect("Choreographer frame dispatch failed");
    }
    fn try_dispatch(&self, event: FrameMessage) -> Result<(), CallbackFailure> {
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        match event {
            FrameMessage::DoFrame => owner.do_frame(nano_time(), 0, default_vsync_data()),
            FrameMessage::RunVsync => {
                let (time, frame, data) = {
                    let mut state = lock(&owner.state);
                    state.pending_vsync = false;
                    (state.pending_timestamp, state.pending_frame, state.pending_data)
                };
                owner.do_frame(time, frame, data)
            }
            FrameMessage::ScheduleVsync => {
                if lock(&owner.state).frame_scheduled { owner.schedule_vsync()?; }
                Ok(())
            }
            FrameMessage::ScheduleCallback(category, _action) => {
                let result = {
                    let mut state = lock(&owner.state);
                    if !state.frame_scheduled && state.callbacks[category]
                        .first().map_or(false, |callback| callback.due_time <= uptime_millis() as i64) {
                        owner.schedule_frame_locked(&mut state, uptime_millis() as i64)
                    } else { Ok(()) }
                };
                // The event payload may retire before Looper reads/destroys a
                // pending scheduling failure. Keep SAME obj/source/Handler owner.
                result
            }
        }
    }
}

pub(super) struct FrameRuntime {
    pub(super) queue: MessageQueue,
    handler: TypedHandler<FrameMessage>,
    receiver: OnceCell<DisplayEventReceiver>,
    original_owner: OnceCell<Weak<dyn InnerHandlerOwner>>,
    state: Mutex<FrameState>,
    pub(super) frame_info: Arc<Mutex<crate::native_frame_info::FrameInfo>>,
    use_vsync: bool,
    use_frame_time: bool,
    skip_warning: i32,
}
impl FrameRuntime {
    pub(super) fn new(queue: MessageQueue, handler: Handler, use_vsync: bool,
        use_frame_time: bool, skip_warning: i32) -> Arc<Self> {
        Arc::new_cyclic(|weak| Self {
            handler: handler.typed(Arc::new(FrameDispatcher { owner: weak.clone() })),
            queue,
            receiver: OnceCell::new(),
            original_owner: OnceCell::new(),
            frame_info: Arc::new(Mutex::new(crate::native_frame_info::FrameInfo::default())),
            state: Mutex::new(FrameState {
                callbacks: std::array::from_fn(|_| Vec::new()),
                frame_scheduled: false,
                callbacks_running: false,
                last_frame_time: i64::MIN,
                last_frame_interval: 0,
                current_frame_time: 0,
                frame_data: default_vsync_data(),
                last_vsync_data: default_vsync_data(),
                frame_interval: 0,
                fps_divisor: 1,
                pending_vsync: false,
                pending_timestamp: 0,
                pending_frame: 0,
                pending_data: default_vsync_data(),
            }),
            use_vsync,
            use_frame_time,
            skip_warning,
        })
    }
    pub(super) fn install_original_owner(&self, owner: &Arc<Choreographer>) {
        let same_owner: Arc<dyn InnerHandlerOwner> = owner.clone();
        // The rejected Weak retires before the invariant assertion, just as
        // the original consumed Result->Option prefix; do not require Debug
        // or turn a repeated issuer into an ignored/successful publication.
        let installed = self.original_owner.set(Arc::downgrade(&same_owner)).is_ok();
        assert!(installed, "one original Choreographer for its FrameRuntime");
    }
    pub(super) fn install_receiver(&self, receiver: DisplayEventReceiver) {
        self.receiver.set(receiver).ok().expect("one DisplayEventReceiver per Choreographer");
    }
    pub(super) fn set_constructor_values(&self, interval: i64, divisor: i32) {
        let mut state = lock(&self.state);
        state.frame_interval = interval;
        state.fps_divisor = divisor;
    }
    fn schedule_vsync(&self) -> Result<(), CallbackFailure> {
        let receiver = self.receiver.get().ok_or_else(|| failure(binder::ExceptionCode::NULL_POINTER,
            "Choreographer display event receiver is null"))?;
        receiver.schedule_vsync().map_err(|status| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,
            format!("Failed to schedule next vertical sync pulse.  status={status}"))))
    }
    fn schedule_frame_locked(&self, state: &mut FrameState, now: i64) -> Result<(), CallbackFailure> {
        if state.frame_scheduled { return Ok(()); }
        state.frame_scheduled = true;
        if self.use_vsync {
            if self.queue.is_current_thread() { self.schedule_vsync() }
            else { posted(self.handler.send_at_front(FrameMessage::ScheduleVsync,
                async_message(1, None))) }
        } else {
            let next = ((state.last_frame_time / 1_000_000).wrapping_add(super::frame_delay_millis())).max(now);
            posted(self.handler.send_at_time(FrameMessage::DoFrame,
                next.max(0) as u64, async_message(0, None)))
        }
    }
    pub(super) fn post(&self, category: i32, callback: &Callback, token: u8,
        delay_millis: i64) -> Result<(), CallbackFailure> {
        self.post_with_source(category, &CallbackAction::Foreign(callback.clone()), token, delay_millis, None)
    }
    /// Same postCallback queue and matching identity. Only a typed in-Framework
    /// consumer supplies the additional lifetime root; SDK wire/layout is unchanged.
    pub(super) fn post_with_source(&self, category: i32, callback: &CallbackAction, token: u8,
        delay_millis: i64, source: Option<&native_application_abi::SourceLease>)
        -> Result<(), CallbackFailure> {
        self.post_action(category, callback, RecordToken::Wire(token), delay_millis, source)
    }
    pub(super) fn post_with_object_token(&self, category: i32, callback: &CallbackAction,
        token: usize, token_source: &native_application_abi::SourceLease, delay_millis: i64,
        source: &native_application_abi::SourceLease) -> Result<(), CallbackFailure> {
        self.post_action(category, callback, RecordToken::Object {
            identity: token, source: token_source.clone() }, delay_millis, Some(source))
    }
    fn post_action(&self, category: i32, callback: &CallbackAction, token: RecordToken,
        delay_millis: i64, source: Option<&native_application_abi::SourceLease>)
        -> Result<(), CallbackFailure> {
        let category = usize::try_from(category).ok().filter(|value| *value < CALLBACK_COUNT)
            .ok_or_else(|| failure(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                "callbackType is invalid"))?;
        let mut state = lock(&self.state);
        let now = uptime_millis() as i64;
        let due = now.wrapping_add(delay_millis);
        let record = CallbackRecord { due_time: due, callback: callback.clone(), token,
            _source: source.cloned() };
        let position = state.callbacks[category].partition_point(|entry| entry.due_time <= due);
        state.callbacks[category].insert(position, record);
        if due <= now { self.schedule_frame_locked(&mut state, now) }
        else {
            let owner = self.original_owner.get().and_then(Weak::upgrade)
                .expect("original Choreographer published before postCallback");
            let action = Arc::new(ScheduledCallback {
                _callback: callback.clone(), _source: source.cloned(), _owner: owner });
            posted(self.handler.send_at_time(FrameMessage::ScheduleCallback(category, action),
                due.max(0) as u64, async_message(2, Some(callback.identity()))))
        }
    }
    pub(super) fn remove(&self, category: i32, callback: Option<&Callback>, token: Option<u8>)
        -> Result<(), CallbackFailure> {
        let callback = callback.map(|callback| CallbackAction::Foreign(callback.clone()));
        self.remove_action(category, callback.as_ref(), token)
    }
    pub(super) fn remove_action(&self, category: i32, callback: Option<&CallbackAction>, token: Option<u8>)
        -> Result<(), CallbackFailure> {
        self.remove_matching(category, callback, token.map(TokenMatch::Wire))
    }
    pub(super) fn remove_object_token(&self, category: i32, callback: Option<&CallbackAction>,
        token: usize) -> Result<(), CallbackFailure> {
        self.remove_matching(category, callback, Some(TokenMatch::Object(token)))
    }
    fn remove_matching(&self, category: i32, callback: Option<&CallbackAction>,
        token: Option<TokenMatch>) -> Result<(), CallbackFailure> {
        let category = usize::try_from(category).ok().filter(|value| *value < CALLBACK_COUNT)
            .ok_or_else(|| failure(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                "callbackType is invalid"))?;
        let identity = callback.map(CallbackAction::identity);
        let mut state = lock(&self.state);
        let mut removed = Vec::new();
        let mut retained = Vec::new();
        for entry in std::mem::take(&mut state.callbacks[category]) {
            if identity.map_or(true, |id| entry.callback.identity() == id)
                && token.map_or(true, |value| entry.token.matches(value)) {
                removed.push(entry);
            } else { retained.push(entry); }
        }
        state.callbacks[category] = retained;
        // Original removeCallbacksInternal removes delayed ScheduleCallback messages only
        // when action is non-null and token is null. FrameCallback removal leaves them queued.
        if let (Some(identity), None) = (identity, token) {
            let _ = self.handler.handler().remove_equal_messages(2, Some(identity as u64));
        }
        drop(state);
        drop(removed);
        Ok(())
    }
    pub(super) fn frame_interval_nanos(&self) -> i64 { lock(&self.state).last_frame_interval }
    pub(super) fn vsync_id(&self) -> i64 {
        lock(&self.state).last_vsync_data.preferred_frame_timeline()
            .map_or(-1, |timeline| timeline.vsync_id)
    }
    pub(super) fn frame_time_nanos(&self) -> Result<i64, CallbackFailure> {
        let state = lock(&self.state);
        if !state.callbacks_running {
            return Err(failure(binder::ExceptionCode::ILLEGAL_STATE,
                "This method must only be called as part of a callback while a frame is in progress."));
        }
        Ok(if self.use_frame_time { state.last_frame_time } else { nano_time() })
    }
    pub(super) fn on_vsync(&self, timestamp: i64, frame: u32,
        data: &VsyncEventData) -> Result<(), CallbackFailure> {
        let now = nano_time();
        let time = if timestamp > now {
            crate::native_log_output::warning(crate::native_log_output::MAIN, TAG,
                &format!("Frame time is {} ms in the future!  Check that graphics HAL is generating vsync timestamps using the correct timebase.",
                    (timestamp - now) as f32 * 0.000001));
            now
        } else { timestamp };
        {
            let mut state = lock(&self.state);
            if state.pending_vsync {
                crate::native_log_output::warning(crate::native_log_output::MAIN, TAG,
                    "Already have a pending vsync event.  There should only be one at a time.");
            }
            state.pending_vsync = true;
            state.pending_timestamp = time;
            state.pending_frame = frame;
            state.pending_data = *data;
        }
        posted(self.handler.send_at_time(FrameMessage::RunVsync,
            (time / 1_000_000).max(0) as u64, async_message(0, None)))
    }
    fn valid_data(data: &VsyncEventData) -> Result<(), CallbackFailure> {
        if data.frame_timelines_length == 0 || data.frame_timelines_length > 7 {
            return Err(failure(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                "Vsync event timelines length must be greater than 0"));
        }
        if data.preferred_frame_timeline().is_none() {
            return Err(failure(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                "Preferred frame timeline index is invalid"));
        }
        Ok(())
    }
    fn resync_data(&self, data: &mut VsyncEventData, jitter: i64)
        -> Result<(), CallbackFailure> {
        let preferred = data.preferred_frame_timeline().expect("validated frame timeline");
        let minimum_deadline = preferred.deadline.wrapping_add(jitter);
        let mut selected = 0;
        while selected < data.frame_timelines_length as usize - 1
            && data.frame_timelines[selected].deadline < minimum_deadline {
            selected += 1;
        }
        if data.frame_timelines[selected].deadline < minimum_deadline {
            *data = self.receiver.get().ok_or_else(|| failure(binder::ExceptionCode::NULL_POINTER,
                "Choreographer display event receiver is null"))?
                .latest_vsync_event_data().map_err(|status| failure(binder::ExceptionCode::NULL_POINTER,
                    &format!("Failed to get latest vsync event data from surface flinger: {status}")))?;
            Self::valid_data(data)?;
        } else {
            data.preferred_frame_timeline_index = selected as u32;
        }
        Ok(())
    }
    fn do_frame(&self, mut time: i64, _frame: u32, data: VsyncEventData)
        -> Result<(), CallbackFailure> {
        // AOSP's outer finally unlocks even when FrameData validation or the scheduled-frame
        // check returns early. This lock is deliberately not reference counted.
        let _unlock = AnimationClockUnlock;
        // FrameData.update precedes the frame-scheduled check in Android 14.
        Self::valid_data(&data)?;
        let mut frame_data = data;
        let interval = data.frame_interval;
        {
            let mut state = lock(&self.state);
            if !state.frame_scheduled { return Ok(()); }
            let intended = time;
            let start = nano_time();
            let jitter = start.wrapping_sub(time);
            if jitter >= interval {
                time = if interval == 0 {
                    crate::native_log_output::info(crate::native_log_output::MAIN, TAG,
                        "Vsync data empty due to timeout");
                    start
                } else {
                    let skipped = jitter / interval;
                    if skipped >= self.skip_warning as i64 {
                        crate::native_log_output::info(crate::native_log_output::MAIN, TAG,
                            &format!("Skipped {skipped} frames!  The application may be doing too much work on its main thread."));
                    }
                    start.wrapping_sub(jitter % interval)
                };
                self.resync_data(&mut frame_data, jitter)?;
            }
            if time < state.last_frame_time {
                self.schedule_vsync()?;
                return Ok(());
            }
            if state.fps_divisor > 1 {
                let since = time.wrapping_sub(state.last_frame_time);
                if since > 0 && since < interval.wrapping_mul(state.fps_divisor as i64) {
                    self.schedule_vsync()?;
                    return Ok(());
                }
            }
            // Original setVsync uses the incoming preferred timeline, not the
            // jitter-resynced FrameData used for this frame's callbacks.
            let timeline = data.preferred_frame_timeline().expect("validated original timeline");
            lock(&self.frame_info).set_vsync(intended, time, timeline.vsync_id,
                timeline.deadline, start, data.frame_interval);
            state.frame_scheduled = false;
            state.last_frame_time = time;
            state.current_frame_time = time;
            state.last_frame_interval = interval;
            state.frame_data = frame_data;
            state.last_vsync_data = data;
        }
        native_animation_utils::lock_animation_clock(time / 1_000_000);
        lock(&self.frame_info).mark_input_handling_start();
        self.do_callbacks(0, interval)?;
        lock(&self.frame_info).mark_animations_start();
        self.do_callbacks(1, interval)?;
        self.do_callbacks(2, interval)?;
        lock(&self.frame_info).mark_perform_traversals_start();
        self.do_callbacks(3, interval)?;
        self.do_callbacks(4, interval)?;
        Ok(())
    }
    fn do_callbacks(&self, category: usize, interval: i64) -> Result<(), CallbackFailure> {
        let (callbacks, time, preparation_error) = {
            let mut state = lock(&self.state);
            let now = nano_time();
            let due = state.callbacks[category]
                .partition_point(|entry| entry.due_time <= now / 1_000_000);
            if due == 0 { return Ok(()); }
            let callbacks: Vec<_> = state.callbacks[category].drain(..due).collect();
            state.callbacks_running = true;
            let mut preparation_error = None;
            if category == CALLBACK_COMMIT && interval > 0 {
                let jitter = now.wrapping_sub(state.current_frame_time);
                if jitter >= 2 * interval {
                    let offset = jitter % interval + interval;
                    state.current_frame_time = now - offset;
                    state.last_frame_time = state.current_frame_time;
                    preparation_error = self.resync_data(&mut state.frame_data, jitter).err();
                }
            }
            (callbacks, state.current_frame_time, preparation_error)
        };
        let mut result = preparation_error.map_or(Ok(()), Err);
        if result.is_ok() {
            for callback in &callbacks {
                if let Err(error) = unsafe { callback.callback.invoke(time) } {
                    result = Err(error);
                    break;
                }
            }
        }
        lock(&self.state).callbacks_running = false;
        // Drop consumer-owned references after releasing the Choreographer monitor.
        drop(callbacks);
        result
    }
}

pub(super) struct FrameDisplayEventReceiver { owner: Weak<FrameRuntime> }
impl FrameDisplayEventReceiver {
    pub(super) fn new(owner: &Arc<FrameRuntime>) -> Self { Self { owner: Arc::downgrade(owner) } }
}
impl DisplayEventListener for FrameDisplayEventReceiver {
    fn on_vsync(&self, timestamp: i64, _: i64, frame: u32, data: &VsyncEventData)
        -> Result<(), CallbackFailure> {
        if let Some(owner) = self.owner.upgrade() { owner.on_vsync(timestamp, frame, data) }
        else { Ok(()) }
    }
    fn on_hotplug(&self, _: i64, _: i64, _: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_mode_changed(&self, _: i64, _: i64, _: i32, _: i64) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_frame_rate_overrides(&self, _: i64, _: i64, _: &[Arc<FrameRateOverride>])
        -> Result<(), CallbackFailure> { Ok(()) }
}
