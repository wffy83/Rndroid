// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FrameTracker, with SF and optional HWUI callbacks on its Handler.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
use crate::native_interaction_jank_monitor::{lock, post_action, InteractionJankMonitor};
use native_application_abi::SourceLease;
use crate::native_choreographer::{Choreographer, RunnableCallback};
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler};
use crate::native_hardware_renderer_observer::{
    FrameMetricsData, HardwareRendererObserver, OnFrameMetricsAvailableListener, FRAME_STATS_COUNT,
};
use crate::native_surface_control_client::{JankData, JankListener, SurfaceControl};
use crate::native_threaded_renderer::ThreadedRenderer;
use native_trace_client::{self as trace, TRACE_TAG_APP};
use native_utf16::EncodeUtf16 as _;
use crate::native_view_root_impl::{SurfaceChangedCallback, ViewRootReference};
use std::{collections::BTreeMap, sync::{Arc, Mutex, Weak}};

pub(in crate::native_interaction_jank_monitor) const END_NORMAL: i32 = 0;
const END_SURFACE_DESTROYED: i32 = 1;
pub(in crate::native_interaction_jank_monitor) const CANCEL_NORMAL: i32 = 16;
const CANCEL_NOT_BEGUN: i32 = 17;
const CANCEL_SAME_VSYNC: i32 = 18;
pub(in crate::native_interaction_jank_monitor) const CANCEL_TIMEOUT: i32 = 19;
const INVALID_VSYNC: i64 = -1;
const CALLBACK_INPUT: i32 = 0;
const FLUSH_DELAY_MS: u64 = 60;
const FINISH_TIMEOUT_MS: u64 = 10_000;
const MAX_FLUSH_ATTEMPTS: u32 = 4;
const SURFACE_DESTROYED_DELAY_MS: u64 = 50;

pub(in crate::native_interaction_jank_monitor) enum Target {
    Surface(Arc<SurfaceControl>),
    View {
        root: ViewRootReference,
        renderer: Arc<ThreadedRenderer>,
    },
}

#[derive(Clone, Copy, Default)]
struct Frame {
    jank_type: Option<i32>,
    metrics: Option<RenderFrame>,
}

#[derive(Clone, Copy)]
struct RenderFrame {
    duration: i64,
    first: bool,
}

struct ViewTracking {
    root: ViewRootReference,
    renderer: Arc<ThreadedRenderer>,
    observer: Arc<HardwareRendererObserver>,
    surface_callback: Arc<dyn SurfaceChangedCallback>,
}

struct State {
    surface: Option<Arc<SurfaceControl>>,
    begin_vsync: i64,
    end_vsync: i64,
    tracing: bool,
    finalized: bool,
    cancelled: bool,
    deferred: Option<RunnableCallback>,
    sf_listener: Option<JankListener>,
    observing_renderer: bool,
    surface_callback_registered: bool,
    finish_callback: Option<CallbackToken>,
    surface_destroyed_callback: Option<CallbackToken>,
    frames: BTreeMap<i64, Frame>,
}

pub(in crate::native_interaction_jank_monitor) struct FrameTracker {
    monitor: Weak<InteractionJankMonitor>,
    cuj: i32,
    name: Vec<u16>,
    display: i32,
    handler: Handler,
    choreographer: Arc<Choreographer>,
    view: Option<ViewTracking>,
    missed_threshold: i32,
    time_threshold_ms: i32,
    state: Mutex<State>,
}

impl FrameTracker {
    pub(in crate::native_interaction_jank_monitor) fn new(monitor: Weak<InteractionJankMonitor>, cuj: i32, tag: &[u16],
        display: i32, target: Target, handler: Handler, thresholds: [i32; 2])
        -> Result<Arc<Self>, CallbackFailure> {
        let name = session_name(cuj, tag);
        let choreographer = Choreographer::get_instance()?;
        let (surface, view) = match target {
            Target::Surface(surface) => (Some(surface), None),
            Target::View { root, renderer } => {
                let surface = root.surface_control();
                let surface = surface.is_valid().then_some(surface);
                (surface, Some((root, renderer)))
            }
        };
        // Publish the weak inward edge only after the fallible observer constructor.
        let binding = Arc::new(std::sync::OnceLock::new());
        let view = view.map(|(root, renderer)| {
            ViewTracking::new(root, renderer, binding.clone(), &handler)
        }).transpose()?;
        let tracker = Arc::new(Self {
            monitor, cuj, name, display, handler, choreographer, view,
            missed_threshold: thresholds[0], time_threshold_ms: thresholds[1],
            state: Mutex::new(State {
                surface, begin_vsync: INVALID_VSYNC, end_vsync: INVALID_VSYNC,
                tracing: false, finalized: false, cancelled: false, deferred: None,
                sf_listener: None, observing_renderer: false, surface_callback_registered: false,
                finish_callback: None, surface_destroyed_callback: None, frames: BTreeMap::new(),
            }),
        });
        binding.set(Arc::downgrade(&tracker)).ok().expect("original callback source assigned once");
        if let Some(view) = &tracker.view {
            view.root.add_surface_changed_callback(view.surface_callback.clone());
            lock(&tracker.state).surface_callback_registered = true;
        }
        Ok(tracker)
    }

    pub(in crate::native_interaction_jank_monitor) fn cuj(&self) -> i32 { self.cuj }

    pub(in crate::native_interaction_jank_monitor) fn handler(&self) -> Handler { self.handler.clone() }

    pub(in crate::native_interaction_jank_monitor) fn begin(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let current = self.choreographer.vsync_id();
        let begin = {
            let mut state = lock(&self.state);
            if state.begin_vsync == INVALID_VSYNC {
                // The selected Configuration builders defer monitoring to the next frame.
                state.begin_vsync = current.wrapping_add(1);
            }
            if state.surface.is_none() || state.deferred.is_some() || state.tracing {
                return Ok(());
            }
            state.begin_vsync
        };
        if current >= begin {
            return self.begin_internal();
        }
        self.mark("deferMonitoring", 0);
        let weak = Arc::downgrade(self);
        let callback = RunnableCallback::new(move || {
            if let Some(tracker) = weak.upgrade() {
                lock(&tracker.state).deferred.take();
                tracker.begin_internal()?;
            }
            Ok(())
        });
        self.choreographer.post_callback(CALLBACK_INPUT, &callback)?;
        lock(&self.state).deferred = Some(callback);
        Ok(())
    }

    fn begin_internal(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let (surface, begin) = {
            let state = lock(&self.state);
            if state.cancelled || state.end_vsync != INVALID_VSYNC || state.tracing {
                return Ok(());
            }
            (state.surface.clone(), state.begin_vsync)
        };
        let Some(surface) = surface else { return Ok(()); };
        let layer = surface.jank_layer_id();
        let weak = Arc::downgrade(self);
        let listener = JankListener::register(&surface, move |frames| {
            if let Some(tracker) = weak.upgrade() {
                let frames = frames.to_vec();
                let handler = tracker.handler();
                // SurfaceFlinger delivers off the UI thread. Its snapshot may
                // race removal; the queued turn checks cancellation/finalization.
                let result = post_action(&handler, None, 0, move || tracker.receive_sf(&frames));
                if let Err(error) = result {
                    crate::native_log_output::warning(crate::native_log_output::MAIN, "FrameTracker",
                        &format!("Could not enqueue jank data: {error:?}"));
                }
            }
        });
        let Some(listener) = listener else { return Ok(()); };
        trace::async_trace_for_track_begin_utf16(TRACE_TAG_APP, Some(&self.name), Some(&self.name), begin as i32);
        self.mark("beginVsync", begin);
        self.mark("layerId", i64::from(layer));
        if let Some(view) = &self.view {
            unsafe { view.renderer.add_observer(&view.observer); }
        }
        let mut state = lock(&self.state);
        state.tracing = true;
        state.sf_listener = Some(listener);
        state.observing_renderer = self.view.is_some();
        Ok(())
    }

    pub(in crate::native_interaction_jank_monitor) fn end(self: &Arc<Self>, reason: i32) -> Result<bool, CallbackFailure> {
        let (begin, end, tracing) = {
            let mut state = lock(&self.state);
            if state.cancelled || state.end_vsync != INVALID_VSYNC {
                return Ok(false);
            }
            state.end_vsync = self.choreographer.vsync_id();
            (state.begin_vsync, state.end_vsync, state.tracing)
        };
        if begin == INVALID_VSYNC {
            return self.cancel(CANCEL_NOT_BEGUN);
        }
        if end <= begin {
            return self.cancel(CANCEL_SAME_VSYNC);
        }
        self.mark("end", i64::from(reason));
        self.mark("endVsync", end);
        if tracing {
            self.end_trace(begin);
        }
        if self.schedule_flush(0).is_err() {
            // If the Looper has retired, it cannot deliver further observations.
            self.finish()?;
        }
        self.notify_retirement(reason);
        Ok(true)
    }

    pub(in crate::native_interaction_jank_monitor) fn cancel(&self, reason: i32) -> Result<bool, CallbackFailure> {
        let tracing_begin = {
            let mut state = lock(&self.state);
            let from_end = matches!(reason, CANCEL_NOT_BEGUN | CANCEL_SAME_VSYNC);
            if state.cancelled || (state.end_vsync != INVALID_VSYNC && !from_end) {
                return Ok(false);
            }
            state.cancelled = true;
            state.frames.clear();
            state.tracing.then_some(state.begin_vsync)
        };
        self.mark("cancel", i64::from(reason));
        if let Some(begin) = tracing_begin {
            self.end_trace(begin);
        }
        self.remove_observers()?;
        self.notify_retirement(reason);
        Ok(true)
    }

    fn end_trace(&self, begin: i64) {
        trace::async_trace_for_track_end_utf16(TRACE_TAG_APP, Some(&self.name), begin as i32);
        lock(&self.state).tracing = false;
    }

    fn notify_retirement(&self, reason: i32) {
        if matches!(reason, END_SURFACE_DESTROYED | CANCEL_NOT_BEGUN | CANCEL_SAME_VSYNC) {
            if let Some(monitor) = self.monitor.upgrade() {
                monitor.retire(self);
            }
        }
    }

    fn schedule_flush(self: &Arc<Self>, attempts: u32) -> Result<(), CallbackFailure> {
        let token = CallbackToken::new();
        let tracker = self.clone();
        let delay = if attempts < MAX_FLUSH_ATTEMPTS { FLUSH_DELAY_MS } else { FINISH_TIMEOUT_MS };
        post_action(&self.handler, Some(token), delay, move || {
            let surface = {
                let mut state = lock(&tracker.state);
                state.finish_callback.take();
                if state.finalized || state.cancelled {
                    return Ok(());
                }
                state.surface.clone()
            };
            if attempts == MAX_FLUSH_ATTEMPTS {
                crate::native_log_output::error(crate::native_log_output::MAIN, "FrameTracker",
                    &format!("force finish cuj, time out: {}", String::from_utf16_lossy(&tracker.name)));
                return tracker.finish();
            }
            if let Some(surface) = surface {
                surface.flush_jank_data();
            }
            if let Err(error) = tracker.schedule_flush(attempts + 1) {
                tracker.finish()?;
                return Err(error);
            }
            Ok(())
        })?;
        lock(&self.state).finish_callback = Some(token);
        Ok(())
    }

    fn receive_sf(&self, frames: &[JankData]) -> Result<(), CallbackFailure> {
        {
            let mut state = lock(&self.state);
            if state.cancelled || state.finalized {
                return Ok(());
            }
            let begin = state.begin_vsync;
            for frame in frames.iter().filter(|frame| frame.vsync_id >= begin) {
                state.frames.entry(frame.vsync_id).or_default().jank_type = Some(frame.jank_type);
            }
        }
        self.finish_if_ready()
    }

    fn receive_metrics(&self, vsync: i64, frame: RenderFrame) -> Result<(), CallbackFailure> {
        {
            let mut state = lock(&self.state);
            if state.cancelled || state.finalized || vsync < state.begin_vsync {
                return Ok(());
            }
            state.frames.entry(vsync).or_default().metrics = Some(frame);
        }
        self.finish_if_ready()
    }

    fn finish_if_ready(&self) -> Result<(), CallbackFailure> {
        let ready = {
            let state = lock(&self.state);
            state.end_vsync != INVALID_VSYNC && state.frames.range(state.end_vsync..).any(|(_, frame)| {
                frame.jank_type.is_some() && (self.view.is_none() || frame.metrics.is_some())
            })
        };
        if ready { self.finish()?; }
        Ok(())
    }

    fn finish(&self) -> Result<(), CallbackFailure> {
        let (frames, end) = {
            let mut state = lock(&self.state);
            if state.finalized || state.cancelled {
                return Ok(());
            }
            state.finalized = true;
            (std::mem::take(&mut state.frames), state.end_vsync)
        };
        self.mark("finish", frames.len() as i64);
        self.remove_observers()?;
        let result = self.summarize(frames.range(..=end));
        self.report(result)
    }

    fn remove_observers(&self) -> Result<(), CallbackFailure> {
        let (listener, renderer, root, deferred, finish, destroyed) = {
            let mut state = lock(&self.state);
            (state.sf_listener.take(), std::mem::take(&mut state.observing_renderer),
                std::mem::take(&mut state.surface_callback_registered), state.deferred.take(),
                state.finish_callback.take(), state.surface_destroyed_callback.take())
        };
        for token in [finish, destroyed].into_iter().flatten() {
            self.handler.remove_callbacks(token, None);
        }
        drop(listener);
        if let Some(view) = &self.view {
            if renderer {
                unsafe { view.renderer.remove_observer(&view.observer); }
            }
            if root {
                view.root.remove_surface_changed_callback(&view.surface_callback);
            }
        }
        if let Some(callback) = deferred {
            self.choreographer.remove_callbacks(CALLBACK_INPUT, &callback)?;
        }
        Ok(())
    }

    fn mark(&self, event: &str, value: i64) {
        if trace::is_tag_enabled(TRACE_TAG_APP) {
            let event = format!("FT#{event}#{value}").to_utf16_vec();
            trace::instant_for_track_utf16(TRACE_TAG_APP, Some(&self.name), Some(&event));
        }
    }
}

impl Drop for FrameTracker {
    fn drop(&mut self) {
        // Also retire registrations if the original Looper discarded queued work.
        let _ = self.remove_observers();
    }
}

struct RootTrackingListener {
    tracker: Arc<std::sync::OnceLock<Weak<FrameTracker>>>,
}

impl SurfaceChangedCallback for RootTrackingListener {
    unsafe fn surface_created(&self, _: &crate::native_surface_sync_group::TransactionReference)
        -> Result<(), CallbackFailure> {
        let Some(tracker) = self.tracker.get().and_then(Weak::upgrade) else { return Ok(()); };
        let handler = tracker.handler();
        let _ = handler.run_with_scissors(move || {
            let surface = tracker.view.as_ref().expect("View tracker").root.surface_control();
            let should_begin = {
                let mut state = lock(&tracker.state);
                if state.surface.is_some() || state.finalized || state.cancelled {
                    return Ok(());
                }
                state.surface = Some(surface);
                state.begin_vsync != INVALID_VSYNC
            };
            if should_begin { tracker.begin()?; }
            Ok(())
        }, 500).map_err(crate::native_interaction_jank_monitor::handler_failure)?;
        Ok(())
    }

    unsafe fn surface_replaced(&self, _: &crate::native_surface_sync_group::TransactionReference)
        -> Result<(), CallbackFailure> {
        Ok(()) // The original callback keeps the same SurfaceControl wrapper.
    }

    unsafe fn surface_destroyed(&self) -> Result<(), CallbackFailure> {
        let Some(tracker) = self.tracker.get().and_then(Weak::upgrade) else { return Ok(()); };
        let currently_scheduled = lock(&tracker.state).surface_destroyed_callback;
        if currently_scheduled.is_some() {
            return Ok(());
        }
        let token = CallbackToken::new();
        let pending = tracker.clone();
        post_action(&tracker.handler, Some(token), SURFACE_DESTROYED_DELAY_MS, move || {
            lock(&pending.state).surface_destroyed_callback.take();
            pending.end(END_SURFACE_DESTROYED)?;
            pending.finish()
        })?;
        lock(&tracker.state).surface_destroyed_callback = Some(token);
        Ok(())
    }
}

struct MetricsListener {
    tracker: Arc<std::sync::OnceLock<Weak<FrameTracker>>>,
    data: Arc<FrameMetricsData>,
}

impl OnFrameMetricsAvailableListener for MetricsListener {
    fn callback_source(&self) -> Result<Option<SourceLease>, CallbackFailure> {
        Ok(self.tracker.get().and_then(Weak::upgrade).map(|tracker| SourceLease::Rust(tracker)))
    }

    unsafe fn on_frame_metrics_available(&self, _dropped: i32) -> Result<(), CallbackFailure> {
        if let Some(tracker) = self.tracker.get().and_then(Weak::upgrade) {
            let frame = RenderFrame {
                duration: self.data.get(16).wrapping_sub(self.data.get(2)),
                first: self.data.get(0) & 1 != 0,
            };
            let vsync = self.data.get(1);
            // HWUI reuses one timing array. Carry this callback's read values to
            // the original next Handler turn rather than a mutable array alias.
            let handler = tracker.handler();
            post_action(&handler, None, 0, move || tracker.receive_metrics(vsync, frame))?;
        }
        Ok(())
    }
}

impl ViewTracking {
    fn new(root: ViewRootReference, renderer: Arc<ThreadedRenderer>,
        tracker: Arc<std::sync::OnceLock<Weak<FrameTracker>>>, handler: &Handler)
        -> Result<Self, CallbackFailure> {
        let data = FrameMetricsData::new(FRAME_STATS_COUNT);
        let listener = Arc::new(MetricsListener { tracker: tracker.clone(), data: data.clone() });
        let observer = HardwareRendererObserver::new(Some(listener), Some(data), Some(handler), false)?;
        let surface_callback = Arc::new(RootTrackingListener { tracker });
        Ok(Self { root, renderer, observer, surface_callback })
    }
}

#[derive(Default)]
struct FrameSummary {
    total: i64,
    missed: i64,
    app_missed: i64,
    sf_missed: i64,
    max_duration: i64,
    max_successive: i64,
}

impl FrameTracker {
    fn summarize<'a>(&self, frames: impl IntoIterator<Item = (&'a i64, &'a Frame)>) -> FrameSummary {
        const APP_DEADLINE_MISSED: i32 = 0x08;
        const SF_DEADLINE_MISSED: i32 = 0x01 | 0x02 | 0x04 | 0x10 | 0x20;
        let mut summary = FrameSummary::default();
        let mut successive = 0;
        for (&vsync, frame) in frames {
            if frame.metrics.is_some_and(|frame| frame.first) {
                continue;
            }
            if let Some(jank) = frame.jank_type {
                summary.total += 1;
                let app = jank & APP_DEADLINE_MISSED != 0;
                let compositor = jank & SF_DEADLINE_MISSED != 0;
                summary.app_missed += i64::from(app);
                summary.sf_missed += i64::from(compositor);
                if app || compositor {
                    summary.missed += 1;
                    successive += 1;
                    summary.max_successive = summary.max_successive.max(successive);
                } else {
                    successive = 0;
                }
                if app {
                    self.warn_frame("Missed App frame", vsync, jank);
                }
                if compositor {
                    self.warn_frame("Missed SF frame", vsync, jank);
                }
                if self.view.is_some() && frame.metrics.is_none() {
                    self.mark("MissedHWUICallback", vsync);
                    self.warn_frame("Missing HWUI jank callback", vsync, jank);
                }
            }
            if let Some(metrics) = frame.metrics {
                summary.max_duration = summary.max_duration.max(metrics.duration);
                if frame.jank_type.is_none() {
                    self.mark("MissedSFCallback", vsync);
                    self.warn_frame("Missing SF jank callback", vsync, 0);
                }
            }
        }
        summary
    }

    fn warn_frame(&self, issue: &str, vsync: i64, jank: i32) {
        crate::native_log_output::warning(crate::native_log_output::MAIN, "FrameTracker",
            &format!("{issue}: vsyncId={vsync}, jankType={jank}, CUJ={}", String::from_utf16_lossy(&self.name)));
    }

    fn report(&self, summary: FrameSummary) -> Result<(), CallbackFailure> {
        let duration_ms = summary.max_duration / 1_000_000;
        for (name, value) in [
            ("missedFrames", summary.missed), ("missedAppFrames", summary.app_missed),
            ("missedSfFrames", summary.sf_missed), ("totalFrames", summary.total),
            ("maxFrameTimeMillis", duration_ms), ("maxSuccessiveMissedFrames", summary.max_successive),
        ] {
            let mut counter = self.name.clone();
            counter.push(u16::from(b'#'));
            counter.extend(name.encode_utf16());
            trace::trace_counter_utf16(TRACE_TAG_APP, Some(&counter), value);
        }
        let missed = self.missed_threshold != -1 && summary.missed >= i64::from(self.missed_threshold);
        let slow = self.view.is_some() && self.time_threshold_ms != -1
            && summary.max_duration as i32 >= self.time_threshold_ms.wrapping_mul(1_000_000);
        if let Some(monitor) = self.monitor.upgrade() {
            if missed || slow {
                monitor.trigger(self.cuj)?;
            }
            if let Some(interaction) = stats_interaction(self.cuj) {
                let resolution = monitor.display_resolution(self.display);
                unsafe {
                    native_framework_stats_log_ui_interaction_frame_info(interaction, summary.total,
                        summary.missed, summary.max_duration, summary.sf_missed, summary.app_missed,
                        summary.max_successive, resolution);
                }
            }
        }
        Ok(())
    }
}

fn session_name(cuj: i32, tag: &[u16]) -> Vec<u16> {
    let name = match cuj {
        65 => "RECENTS_SCROLLING",
        69 => "IME_INSETS_ANIMATION",
        _ => "UNKNOWN",
    };
    let mut result = format!("J<{name}").to_utf16_vec();
    if !tag.is_empty() {
        result.extend("::".encode_utf16());
        let available = 100 - name.len();
        if tag.len() > available {
            result.extend(&tag[..available - 3]);
            result.extend("...".encode_utf16());
        } else {
            result.extend(tag);
        }
    }
    result.push(u16::from(b'>'));
    result
}

fn stats_interaction(cuj: i32) -> Option<i32> {
    match cuj {
        65 => Some(66),
        69 => Some(70),
        _ => None,
    }
}

extern "C" {
    fn native_framework_stats_log_ui_interaction_frame_info(kind: i32, total: i64, missed: i64,
        max_duration: i64, sf_missed: i64, app_missed: i64, max_successive: i64, resolution: i32);
}
