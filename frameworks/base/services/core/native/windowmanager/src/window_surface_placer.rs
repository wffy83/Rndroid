// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The one WindowSurfacePlacer created after BLASTSyncEngine. Its Traverser is a distinct
//! object that targets the same WMS; no traversal is posted by the constructor.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::wms_instance::WindowManagerService;
use native_framework::native_handler_runtime::{
    CallbackFailure, CallbackToken, Handler, HandlerError, MessageOptions, TypedEventDispatcher,
    TypedHandler,
};
use std::io;
use std::sync::{Arc, Mutex, Weak};

// Diagnostic boot selection is independent of verbose tracing. Use the original
// Log tag switch; errors remain observable without tracing every normal step.
pub(super) fn placement_diagnostics_enabled() -> bool {
    native_framework::native_log_output::is_loggable("NativeWindowDiag", 2)
}

// Only a borrowed producer readout: no Throwable formatter, Display/errno inference,
// message/cause payload or consumed/replaced CF. UNKNOWN remains UNKNOWN.
pub(super) fn placement_failure_fields(failure: Option<&CallbackFailure>) -> String {
    let Some(failure) = failure else { return "status=ok".to_owned(); };
    let readout = native_framework::native_throwable_sdk::borrowed_readout(failure);
    let root = readout.as_ref().and_then(|readout| unsafe { readout.root() });
    let class = root.as_ref().and_then(|root| unsafe { root.description.as_ref() })
        .and_then(|description| description.resolved_class_name()).unwrap_or("UNKNOWN");
    let category = if readout.is_some() { "producer_readout" } else { "opaque" };
    format!("status=error category={category} throwable={class} runtime_exception_flag={:?} java_error_flag={:?} thread_death_flag={:?} membership={:?} original_failure_preserved=true payload=REDACTED",
        readout.as_ref().map(|readout| readout.operations.runtime_exception),
        readout.as_ref().map(|readout| readout.operations.java_error),
        readout.as_ref().map(|readout| readout.operations.thread_death),
        native_framework::native_throwable_sdk::catch_membership(failure))
}

#[allow(dead_code)]
struct PlacerState {
    in_layout: bool,
    layout_repeat_count: i32,
    traversal_scheduled: bool,
    defer_depth: i32,
    deferred_requests: i32,
}

/// The original `mPerformSurfacePlacement = new Traverser()` field identity.
#[allow(dead_code)]
pub(in crate::window_manager) struct Traverser {
    service: Weak<WindowManagerService>,
}

impl TypedEventDispatcher<()> for Traverser {
    fn dispatch(&self, event: ()) {
        self.try_dispatch(event)
            .expect("WMS Traverser dispatch failure on direct callback invocation");
    }

    fn try_dispatch(&self, (): ()) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::Other, "WMS released before Traverser ran")))?;
        let global_lock = service.global_lock_for_animator()?;
        global_lock.with_lock(|| service.perform_surface_placement_locked())
    }
}

// The resident Runnable is inward. Posting its original identity adds only the
// queued enclosing-WMS lease; it is retired after the Runtime's dispatch tail.
struct QueuedTraverser {
    runnable: Arc<Traverser>,
    source: Arc<WindowManagerService>,
}

impl TypedEventDispatcher<()> for QueuedTraverser {
    fn dispatch(&self, event: ()) {
        self.try_dispatch(event).expect("WMS Traverser dispatch failure");
    }

    fn try_dispatch(&self, event: ()) -> Result<(), CallbackFailure> {
        self.runnable.try_dispatch(event)
    }
}

/// Original WMS-owned surface placer. The phase-200 traversal reaches its early
/// not-display-ready gate; the later ready Root/DisplayContent transaction is separate.
#[allow(dead_code)]
pub(in crate::window_manager) struct WindowSurfacePlacer {
    service: Weak<WindowManagerService>,
    state: Mutex<PlacerState>,
    traverser: Arc<Traverser>,
    animation_messages: TypedHandler<()>,
    traverser_token: CallbackToken,
}

impl WindowSurfacePlacer {
    fn diagnostic(&self, service: &WindowManagerService, phase: &str, detail: &str,
        failure: Option<&CallbackFailure>) {
        // Copy scalars and end the storage loan before logging/readout callbacks.
        let (in_layout, scheduled, depth, requests, repeat) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.in_layout, state.traversal_scheduled, state.defer_depth,
                state.deferred_requests, state.layout_repeat_count)
        };
        native_framework::native_log_output::info_record(3, "NativeWindowDiag",
            &format!("DIAG placement owner=WindowSurfacePlacer phase={phase} wms=0x{:x} placer=0x{:x} local_identity=true sequence={} current_binder_pid={} current_binder_uid={} in_layout={in_layout} scheduled={scheduled} defer_depth={depth} deferred_requests={requests} repeat={repeat} {detail} {}",
                service as *const WindowManagerService as usize, self as *const Self as usize,
                service.transaction_sequence_for_window(), binder::ThreadState::get_calling_pid(),
                binder::ThreadState::get_calling_uid(), placement_failure_fields(failure)));
    }

    /// Original isInLayout, read on the same WMS-owned placer under mGlobalLock.
    pub(in crate::window_manager) fn is_in_layout(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_layout
    }
    /// ATMS reads this before its first defer to reset only that deferred scope's reasons.
    /// The caller already holds the shared ATMS/WMS global monitor.
    pub(in crate::window_manager) fn is_layout_deferred(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .defer_depth > 0
    }

    pub(in crate::window_manager) fn defer_layout(&self) {
        let mut state = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.defer_depth = state.defer_depth.wrapping_add(1);
    }

    /// Mirrors continueLayout: decrement even for an unmatched call, and make one synchronous
    /// placement after the last defer when either a reason or a direct request is pending.
    pub(in crate::window_manager) fn continue_layout(&self, has_changes: bool)
        -> Result<(), CallbackFailure> {
        let should_place = {
            let mut state = self.state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.defer_depth = state.defer_depth.wrapping_sub(1);
            if state.defer_depth > 0 {
                return Ok(());
            }
            has_changes || state.deferred_requests > 0
        };
        if should_place {
            self.perform_surface_placement()?;
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .deferred_requests = 0;
        }
        Ok(())
    }

    /// The same synchronous placer is used by Policy's early updateRotation and by the
    /// AnimationThread Traverser. Callers hold the shared ATMS/WMS global monitor.
    pub(in crate::window_manager) fn perform_surface_placement(&self)
        -> Result<(), CallbackFailure> {
        self.perform_surface_placement_with_force(false)
    }

    pub(in crate::window_manager) fn perform_surface_placement_with_force(&self, force: bool)
        -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::Other, "WMS released before surface placement")))?;
        let diagnostics = placement_diagnostics_enabled();
        if diagnostics { self.diagnostic(&service, "enter", &format!("force={force}"), None); }
        let result = (|| {
        let mut state = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.defer_depth > 0 && !force {
            state.deferred_requests = state.deferred_requests.wrapping_add(1);
            drop(state);
            if diagnostics { self.diagnostic(&service, "deferred", "", None); }
            return Ok(());
        }
        drop(state);
        for pass in 0..6 {
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .traversal_scheduled = false;
            if diagnostics { self.diagnostic(&service, "pass_enter", &format!("pass={pass}"), None); }
            let placed = self.perform_surface_placement_loop(&service, diagnostics);
            if diagnostics || placed.is_err() { self.diagnostic(&service, "pass_return", &format!("pass={pass}"), placed.as_ref().err()); }
            placed?;
            // This is the same retained Traverser callback, not all AnimationThread work.
            self.animation_messages.handler().remove_callbacks(self.traverser_token, None);
            if !self.state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).traversal_scheduled {
                break;
            }
        }
        service.clear_root_wallpaper_action_pending_after_placement()
        })();
        if diagnostics || result.is_err() { self.diagnostic(&service, "return", "", result.as_ref().err()); }
        result
    }

    fn perform_surface_placement_loop(
        &self, service: &Arc<WindowManagerService>, diagnostics: bool,
    ) -> Result<(), CallbackFailure> {
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_layout {
            if diagnostics { self.diagnostic(service, "reentry", "skipped=true", None); }
            // The production Java branch warns and skips recursive layout.
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "WindowManager",
                "performLayoutAndPlaceSurfacesLocked called while in layout");
            return Ok(());
        }
        if service.default_display_waiting_for_config()? {
            if diagnostics { self.diagnostic(service, "waiting_for_config", "", None); }
            return Ok(());
        }
        if !service.display_ready_for_display_content() {
            if diagnostics { self.diagnostic(service, "display_not_ready", "", None); }
            return Ok(());
        }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .in_layout = true;
        if diagnostics { self.diagnostic(service, "layout_enter", "", None); }
        if service.has_force_removes_for_surface() {
            while let Some(window) = service.pop_force_remove_for_surface() {
                let mut message: Vec<u16> = "Force removing: ".to_utf16_vec();
                message.extend(window.diagnostic_string());
                native_framework::native_log_println::println_buffer(3, 4,
                    crate::window_manager::WINDOW_MANAGER_LOG_TAG, &message);
                if diagnostics { self.diagnostic(service, "force_remove", "", None); }
                window.window.remove_immediately()?;
            }
            native_framework::native_log_output::warning_record(3, "WindowManager",
                "Due to memory failure, waiting a bit for next layout");
            // Original fresh Object monitor, on this same traversal thread.
            // Its wait consumes InterruptedException and restores ownership.
            let temporary = native_framework::native_monitor_client::Monitor::new();
            let guard = temporary.enter();
            match guard.wait(250, 0) {
                Ok(()) | Err(native_framework::native_monitor_client::WaitError::Interrupted) => {},
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        // Force removals and their wait are outside this original RuntimeException catch.
        // Error/opaque failures leave mInLayout set; only normal return or the actual
        // RuntimeException catch clears it, before the original Slog.wtf call.
        let placed: Result<(), CallbackFailure> = (|| {
            if diagnostics { self.diagnostic(service, "root_call", "", None); }
            service.perform_root_surface_placement_prefix()?;
            if diagnostics { self.diagnostic(service, "root_return", "", None); }
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .in_layout = false;
            if service.root_is_layout_needed_for_placement()? {
                let repeat = {
                    let mut state = self.state.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.layout_repeat_count = state.layout_repeat_count.wrapping_add(1);
                    state.layout_repeat_count
                };
                if repeat < 6 {
                    self.request_traversal()?;
                } else {
                    native_framework::native_log_output::error_record(3, "WindowManager",
                        "Performed 6 layouts in a row. Skipping");
                    self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .layout_repeat_count = 0;
                }
            } else {
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .layout_repeat_count = 0;
            }
            if service.windows_changed_for_placement()
                && service.has_window_change_listeners_for_placement() {
                service.schedule_report_windows_change()?;
            }
            Ok(())
        })();
        match placed {
            Err(failure) if crate::window_manager::root_window_container::is_caught_runtime_exception(&failure) => {
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .in_layout = false;
                self.diagnostic(service, "runtime_exception_caught", "", Some(&failure));
                let reported = crate::window_manager::root_window_container::report_caught_runtime_exception_at(failure,
                    "Unhandled exception while laying out windows");
                if diagnostics || reported.is_err() { self.diagnostic(service, "runtime_exception_report_return", "", reported.as_ref().err()); }
                reported
            },
            other => {
                if diagnostics || other.is_err() { self.diagnostic(service, "loop_return", "", other.as_ref().err()); }
                other
            },
        }
    }

    /// Coalesces on the original Traverser identity and posts to WMS.mAnimationHandler.
    pub(in crate::window_manager) fn request_traversal(&self) -> Result<(), CallbackFailure> {
        let mut state = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.traversal_scheduled {
            return Ok(());
        }
        state.traversal_scheduled = true;
        if state.defer_depth > 0 {
            state.deferred_requests = state.deferred_requests.wrapping_add(1);
            return Ok(());
        }
        drop(state);
        let options = MessageOptions {
            callback_token: Some(self.traverser_token),
            ..MessageOptions::default()
        };
        let service = self.service.upgrade().ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::Other, "WMS released before traversal post")))?;
        let queued = self.animation_messages.handler().typed(Arc::new(QueuedTraverser {
            runnable: self.traverser.clone(), source: service.clone(),
        }));
        match queued.send((), options) {
            // Handler.post returns false after Looper quit; Java leaves the scheduled bit set.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) =>
                Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::window_manager) fn new(
        service: &Arc<WindowManagerService>, animation_handler: &Handler,
    ) -> Arc<Self> {
        // Java allocates Traverser in a field initializer before this constructor's body.
        let traverser = Arc::new(Traverser {
            service: Arc::downgrade(service),
        });
        let animation_messages = animation_handler.typed(traverser.clone());
        Arc::new(Self {
            service: Arc::downgrade(service),
            state: Mutex::new(PlacerState {
                in_layout: false,
                layout_repeat_count: 0,
                traversal_scheduled: false,
                defer_depth: 0,
                deferred_requests: 0,
            }),
            traverser,
            animation_messages,
            traverser_token: CallbackToken::new(),
        })
    }
}

impl WindowSurfacePlacer {
    pub(in crate::window_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix:&[u16])->Result<(),CallbackFailure>{
        let scheduled=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).traversal_scheduled;
        crate::window_manager::wms_instance::anr_diagnostics::line_prefix_str(writer,prefix,
            &format!("mTraversalScheduled={scheduled}"))
    }
}
