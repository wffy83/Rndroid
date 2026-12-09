// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Constructor state for WMS WindowTracing and TransitionTracer. Each has its own instance
//! of the shared core TraceBuffer implementation; neither starts tracing at construction.

use crate::window_manager::wms_instance::WindowManagerService;
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::ActivityTaskTransitionTracer;
use crate::native_activity_task_manager::WindowManagerGlobalLock;
use native_framework::native_choreographer_client::{Choreographer, FrameCallback};
use native_framework::native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_framework::native_trace_buffer_owner::TraceBuffer;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

const WINDOW_BUFFER_CAPACITY_TRIM: i32 = 10_240 * 1_024;
const TRANSITION_BUFFER_CAPACITY_ALWAYS_ON: i32 = 15 * 1_024;
const WINDOW_TRACE_FILE: &str = "/data/misc/wmtrace/wm_trace.winscope";

#[allow(dead_code)]
struct WindowTraceState {
    log_level: i32,
    log_on_frame: bool,
    enabled: bool,
    scheduled: bool,
}

/// WMS's WindowTracing identity, on the DisplayThread's APP-source Choreographer.
#[allow(dead_code)]
pub(in crate::window_manager) struct WindowTracing {
    service: Weak<WindowManagerService>,
    choreographer: Choreographer,
    global_lock: WindowManagerGlobalLock,
    enabled_lock: Monitor,
    trace_file: PathBuf,
    buffer: TraceBuffer,
    frame_callback: FrameCallback,
    state: Mutex<WindowTraceState>,
    enabled_lock_free: AtomicBool,
}

impl WindowTracing {
    pub(in crate::window_manager) fn create_default_and_start_looper(
        service: &Arc<WindowManagerService>,
        choreographer: Choreographer,
        global_lock: WindowManagerGlobalLock,
    ) -> Arc<Self> {
        let service_ref = Arc::downgrade(service);
        Arc::new_cyclic(move |self_ref: &Weak<Self>| {
            // Java's mEnabledLock and mFrameCallback field initializers precede body
            // assignments; no frame callback is posted by this constructor.
            let enabled_lock = Monitor::new();
            let callback_ref = self_ref.clone();
            let frame_callback = FrameCallback::new(move |_frame_time_nanos| {
                callback_ref
                    .upgrade()
                    .ok_or_else(|| {
                        CallbackFailure::new(io::Error::new(
                            io::ErrorKind::Other,
                            "WindowTracing frame after owner release",
                        ))
                    })?
                    .on_frame()
            });
            let trace_file = PathBuf::from(WINDOW_TRACE_FILE);
            let buffer = TraceBuffer::new(WINDOW_BUFFER_CAPACITY_TRIM);
            // setLogLevel(TRIM) calls setBufferCapacity even though the constructor
            // already supplied that same capacity. Keep both calls and Log.i order.
            native_framework::native_log_output::info(
                native_framework::native_log_output::MAIN,
                "WindowTracing",
                "Setting window tracing log level to 1",
            );
            native_framework::native_log_output::info(
                native_framework::native_log_output::MAIN,
                "WindowTracing",
                "Setting window tracing buffer capacity to 10485760bytes",
            );
            buffer.set_capacity(WINDOW_BUFFER_CAPACITY_TRIM);
            Self {
                service: service_ref,
                choreographer,
                global_lock,
                enabled_lock,
                trace_file,
                buffer,
                frame_callback,
                state: Mutex::new(WindowTraceState {
                    log_level: 1,
                    log_on_frame: false,
                    enabled: false,
                    scheduled: false,
                }),
                enabled_lock_free: AtomicBool::new(false),
            }
        })
    }

    /// Original WindowTracing.logState first observes its own volatile enabled
    /// field. WMS.closeSurfaceTransaction calls this even when tracing is off.
    /// No construction or Home caller enables tracing; enabling belongs to the
    /// original startTrace/shell entries, not this logging consumer.
    pub(in crate::window_manager) fn log_state(&self, where_: &str) -> Result<(), CallbackFailure> {
        if !self.enabled_lock_free.load(Ordering::SeqCst) {
            return Ok(());
        }
        let on_frame = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).log_on_frame;
        if on_frame {
            {
                let mut state = self.state.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.scheduled { return Ok(()); }
                state.scheduled = true;
            }
            // Commit scheduled before posting, exactly as Java schedule(). The
            // native field guard is not borrowed across Choreographer's callback.
            self.choreographer.post_frame_callback(&self.frame_callback)
        } else {
            self.log(where_)
        }
    }

    fn on_frame(&self) -> Result<(), CallbackFailure> {
        self.log("onFrame")
    }

    fn log(&self, _where_: &str) -> Result<(), CallbackFailure> {
        // The original positive tracing entry is outside the selected Home path.
        // It must be paired with WMS.dumpDebugLocked/proto/buffer before startTrace
        // can enable this same instance; do not publish an enabled writer or a
        // successful empty dump. This does not mark WindowTracing implemented.
        Err(CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other,
            "WindowTracing enabled log/dump/buffer path is not connected",
        )))
    }
}

/// The independent always-on TransitionTracer ring; active tracing starts false.
#[allow(dead_code)]
pub(in crate::window_manager) struct TransitionTracer {
    buffer: TraceBuffer,
    enabled_lock: Monitor,
    active_tracing_enabled: AtomicBool,
}

#[cfg(target_os = "android")]
impl ActivityTaskTransitionTracer for TransitionTracer {}

impl TransitionTracer {
    pub(in crate::window_manager) fn new() -> Self {
        Self {
            buffer: TraceBuffer::new(TRANSITION_BUFFER_CAPACITY_ALWAYS_ON),
            enabled_lock: Monitor::new(),
            active_tracing_enabled: AtomicBool::new(false),
        }
    }
}
