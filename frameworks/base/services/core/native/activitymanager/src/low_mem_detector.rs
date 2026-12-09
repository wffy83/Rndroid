// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original AMS LowMemDetector: shared PSI backend, original Thread and pressure monitor.
use native_monitor_client::Monitor;
use native_thread_client::Thread;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;

struct PressureState {
    monitor: Monitor,
    pressure: AtomicI32,
    available: AtomicBool,
}

/// The detector constructed by AMS and retained by that AMS instance's AppProfiler.
/// PSI initialization failure is original unavailability, not a constructor failure.
pub struct LowMemDetector {
    state: Arc<PressureState>,
    // Retain mLowMemThread even when native init fails and the Thread remains NEW.
    // The run callback retains only pressure state, so no owner/Thread Arc cycle is created.
    _thread: Thread,
}

impl LowMemDetector {
    /// Original isAvailable, including the worker's epoll-failure transition.
    pub fn is_available(&self) -> bool {
        self.state.available.load(Ordering::Relaxed)
    }

    /// Original getMemFactor under mPressureStateLock. This is raw PSI pressure, not
    /// AppProfiler's last-memory-level/override projection exposed through AMS.
    pub fn get_mem_factor(&self) -> i32 {
        let _guard = self.state.monitor.enter();
        self.state.pressure.load(Ordering::Relaxed)
    }
}

#[cfg(target_os = "android")]
mod device {
    use super::*;
    use native_framework::native_handler_runtime::CallbackFailure;
    use native_thread_client::{ConstructionError, Run, StartResult, UncaughtFailure};
    use std::ffi::c_void;

    extern "C" {
        fn native_low_mem_detector_init() -> i32;
        fn native_low_mem_detector_wait_for_pressure() -> i32;
    }

    // Keep unavailable original Thread outcomes rather than inventing an exception category
    // or replacing PSI initialization failure with a Thread failure (or vice versa).
    #[derive(Debug)]
    enum ThreadFailure {
        Construction(ConstructionError),
        Start(StartResult),
    }
    impl std::fmt::Display for ThreadFailure {
        fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Construction(error) => write!(output, "LowMemThread construction: {error:?}"),
                Self::Start(error) => write!(output, "LowMemThread start: {error:?}"),
            }
        }
    }
    impl std::error::Error for ThreadFailure {}

    unsafe extern "C" fn release(context: *mut c_void) {
        drop(Arc::from_raw(context.cast::<PressureState>()));
    }

    unsafe extern "C" fn run(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
        let state = &*context.cast::<PressureState>();
        loop {
            // The original native owner supplies EINTR retry, maximum event pressure and
            // the one-second high-pressure timeout. Do not add polling or a Rust PSI parser.
            let pressure = native_low_mem_detector_wait_for_pressure();
            if pressure == -1 {
                state.available.store(false, Ordering::Relaxed);
                break;
            }
            let _guard = state.monitor.enter();
            state.pressure.store(pressure, Ordering::Relaxed);
        }
        UncaughtFailure::success()
    }

    impl LowMemDetector {
        pub(crate) fn new() -> Result<Arc<Self>, CallbackFailure> {
            let state = Arc::new(PressureState {
                monitor: Monitor::new(),
                pressure: AtomicI32::new(0), // ADJ_MEM_FACTOR_NORMAL field initializer.
                available: AtomicBool::new(false),
            });
            let context = Arc::into_raw(state.clone()).cast_mut().cast::<c_void>();
            let body = Run {
                context,
                invoke: run,
                release,
            };
            // LowMemThread has no named constructor: retain original Thread-N allocation,
            // parent group/priority/daemon inheritance, and constructor-before-native-init.
            let thread = match unsafe { Thread::create_unnamed(Some(body)) } {
                Ok(thread) => thread,
                Err(error) => {
                    // Thread only adopts Run on successful construction.
                    unsafe { release(context) };
                    return Err(match error.uncaught() {
                        Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                        None => CallbackFailure::new(ThreadFailure::Construction(error)),
                    });
                }
            };
            let detector = Arc::new(Self {
                state,
                _thread: thread,
            });
            if unsafe { native_low_mem_detector_init() } == 0 {
                detector.state.available.store(true, Ordering::Relaxed);
                let started = unsafe { detector._thread.start() };
                if started.code != 0 {
                    // Original start failure escapes after mAvailable became true. It is not
                    // an unavailable-detector result, and there is no new native teardown.
                    return Err(
                        match native_thread_client::start_failure_uncaught(&started) {
                            Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                            None => CallbackFailure::new(ThreadFailure::Start(started)),
                        },
                    );
                }
            }
            Ok(detector)
        }
    }
}
