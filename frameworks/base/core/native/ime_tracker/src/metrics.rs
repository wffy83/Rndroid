// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ImeJankTracker/ImeLatencyTracker consumers; common LOGGER has no View backedge.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_ime_tracker_token::Token;
use std::sync::Arc;

/// The original anonymous InsetsController.mJankContext, shared by all default listeners.
pub trait InputMethodJankContext: Send + Sync {
    /// Original display Context getter, with its actual nullable result.
    fn display_context(&self) -> Option<Arc<dyn crate::native_view::ViewContext>>;
    /// Original IME consumer control's same nullable leash wrapper.
    fn target_surface_control(&self) -> Option<Arc<crate::native_surface_control_client::SurfaceControl>>;
    /// Original display Context.getPackageName at its actual evaluation point.
    fn host_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure>;
}
/// Original stateless JANK_TRACKER instance; monitoring authority belongs to the monitor.
pub struct ImeJankTracker;
static JANK: ImeJankTracker = ImeJankTracker;
/// Original stateless LATENCY_TRACKER instance; sessions remain in LatencyTracker.
pub struct ImeLatencyTracker;
static LATENCY: ImeLatencyTracker = ImeLatencyTracker;
/// All nonconstant ImeTracker fields share the original initialization with LOGGER.
pub fn for_jank() -> Result<&'static ImeJankTracker, CallbackFailure> {
    crate::native_ime_tracker::for_logging()?;
    Ok(&JANK)
}
/// Same interface initialization occurs even with a null statistics token.
pub fn for_latency() -> Result<&'static ImeLatencyTracker, CallbackFailure> {
    crate::native_ime_tracker::for_logging()?;
    Ok(&LATENCY)
}
impl ImeJankTracker {
    /// Original two short-circuit getters, then builder getters again in parameter order.
    pub fn on_request_animation(&self, context: &dyn InputMethodJankContext,
        animation_type: i32, separated: bool) -> Result<(), CallbackFailure> {
        if context.display_context().is_none() || context.target_surface_control().is_none() {
            return Ok(());
        }
        let display = context.display_context();
        let surface = context.target_surface_control();
        let mut tag = format!("{animation_type}@{}@", if separated { 0 } else { 1 })
            .to_utf16_vec();
        match context.host_package_name()? {
            Some(package) => tag.extend(package),
            None => tag.extend("null".encode_utf16()),
        }
        let builder = crate::native_interaction_jank_monitor::SurfaceConfigurationBuilder {
            cuj: 69, context: display, surface, tag,
        };
        // getInstance follows builder/tag construction, not either nullable early return.
        crate::native_interaction_jank_monitor::get_instance()?.begin(builder)?;
        Ok(())
    }
    /// No nullable-leash guard: original cancellation always initializes/posts to the monitor.
    pub fn on_cancel_animation(&self) -> Result<(), CallbackFailure> {
        crate::native_interaction_jank_monitor::get_instance()?.cancel(69)?;
        Ok(())
    }
    /// No token/leash/type guard: original end always posts before live tracker lookup.
    pub fn on_finish_animation(&self) -> Result<(), CallbackFailure> {
        crate::native_interaction_jank_monitor::get_instance()?.end(69)?;
        Ok(())
    }
}
impl ImeLatencyTracker {
    fn current_tracker(&self) -> Result<crate::native_latency_tracker_platform::LatencyTrackerReference, CallbackFailure> {
        // Default InsetsController latencyContext.getAppContext evaluates currentApplication
        // even when token is null; getInstance then ignores that argument and performs its
        // separate first-holder currentApplication read. Retain the original argument until return.
        let _argument = crate::native_activity_thread_package_manager::current_application_lease();
        crate::native_latency_tracker_platform::get_instance()
    }
    /// Original reason gate precedes currentApplication/getInstance and the
    /// display-reason label. Token/origin are unused by this latency receiver.
    pub fn on_request_hide(&self, _token: Option<&Token>, _origin: i32, reason: i32)
        -> Result<(), CallbackFailure> {
        self.start_request_latency(reason, 21)
    }
    /// Starts the original ACTION_REQUEST_IME_SHOWN latency session.
    pub fn on_request_show(&self, _token: Option<&Token>, _origin: i32, reason: i32)
        -> Result<(), CallbackFailure> {
        self.start_request_latency(reason, 20)
    }
    fn start_request_latency(&self, reason: i32, action: i32) -> Result<(), CallbackFailure> {
        if !matches!(reason, 1 | 4 | 26 | 28 | 3 | 5) { return Ok(()); }
        let tracker = self.current_tracker()?;
        let tag = crate::native_input_method_debug::soft_input_display_reason_to_string(reason)
            .to_utf16_vec();
        tracker.on_action_start(action, Some(&tag))
    }
    /// Original show failure cancels the same shown latency session.
    pub fn on_show_failed(&self, token: Option<&Token>, phase: i32)
        -> Result<(), CallbackFailure> {
        self.on_show_cancelled(token, phase)
    }
    /// Original onHideFailed delegates to onHideCancelled, including its
    /// currentApplication argument evaluation and the live session lookup.
    pub fn on_hide_failed(&self, token: Option<&Token>, phase: i32)
        -> Result<(), CallbackFailure> {
        self.on_hide_cancelled(token, phase)
    }
    /// Token is unused by the original latency receiver; null does not skip initialization.
    pub fn on_shown(&self, _token: Option<&Token>) -> Result<(), CallbackFailure> {
        self.current_tracker()?.on_action_end(20)
    }
    /// Original ACTION_REQUEST_IME_HIDDEN end on the same tracker.
    pub fn on_hidden(&self, _token: Option<&Token>) -> Result<(), CallbackFailure> {
        self.current_tracker()?.on_action_end(21)
    }
    /// Original cancellation ignores token and phase, but still evaluates latency context.
    pub fn on_show_cancelled(&self, _token: Option<&Token>, _phase: i32) -> Result<(), CallbackFailure> {
        self.current_tracker()?.on_action_cancel(20)
    }
    /// Original cancellation of the actual hidden action's same session.
    pub fn on_hide_cancelled(&self, _token: Option<&Token>, _phase: i32) -> Result<(), CallbackFailure> {
        self.current_tracker()?.on_action_cancel(21)
    }
}
