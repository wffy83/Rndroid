// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The same original IME consumer, with its superclass state/control object.
//! Only an actual IMM registration acquires the enclosing Controller/Root lease.
#[cfg(native_framework_libcore)]
use crate::{native_process_uid, native_trace_client};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_insets_controller::{Consumer, InsetsController, IME};
use crate::native_insets_controller::source_consumer::{InsetsSourceConsumer, ANIMATION_STATE_HIDE, ANIMATION_STATE_SHOW};
use native_application_abi::SourceLease;
use native_handler_runtime::CallbackFailure;
use crate::native_input_method_manager::{ImeConsumer, InputMethodManager};
use crate::native_insets_source_control::InsetsSourceControl;
use std::sync::{Arc, Weak, atomic::{AtomicBool, Ordering}};

pub(in crate::native_insets_controller) struct ImeInsetsSourceConsumer {
    pub(in crate::native_insets_controller) base: InsetsSourceConsumer,
    has_pending_request: AtomicBool,
    requested_visible_awaiting_control: AtomicBool,
}
impl ImeInsetsSourceConsumer {
    pub(in crate::native_insets_controller) fn new(id: i32, controller: Weak<InsetsController>) -> Self {
        Self { base: InsetsSourceConsumer::new(id, IME, controller),
            has_pending_request: AtomicBool::new(false),
            requested_visible_awaiting_control: AtomicBool::new(false) }
    }
    fn imm(&self) -> Result<Arc<InputMethodManager>, CallbackFailure> {
        // No consumer field guard spans the original Context service getter.
        self.base.controller().host().input_method_manager()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn client_dump(&self, where_: &str) -> Result<(), CallbackFailure> {
        // Java evaluates getInstance, then the Host's real IMM argument even
        // when tracing later reports disabled; neither read is short-circuited.
        let tracing = crate::native_ime_tracing::get_instance()?;
        let imm = self.base.controller().host().input_method_manager()?;
        tracing.trigger_client_dump(Some(&where_.to_utf16_vec()),
            imm.as_deref().map(|imm| imm as &dyn crate::native_ime_tracing::ClientDump), None)
    }
    pub(in crate::native_insets_controller) fn is_requested_visible_awaiting_control(&self) -> bool {
        self.base.is_show_requested()
            || self.requested_visible_awaiting_control.load(Ordering::Relaxed)
    }
    pub(in crate::native_insets_controller) fn apply_local_visibility_override(&self) -> Result<bool, CallbackFailure> {
        self.client_dump("ImeInsetsSourceConsumer#applyLocalVisibilityOverride")?;
        Ok(self.base.apply_local_visibility_override())
    }
    pub(in crate::native_insets_controller) fn on_animation_state_changed(&self, actual: &Consumer, running: bool)
        -> Result<bool, CallbackFailure> {
        if !running { self.client_dump("ImeInsetsSourceConsumer#onAnimationFinished")?; }
        let changed = self.base.on_animation_state_changed(actual, running)?;
        if !self.base.is_show_requested() {
            self.requested_visible_awaiting_control.store(false, Ordering::Relaxed);
            if !running && !self.has_pending_request.load(Ordering::Relaxed) {
                self.notify_hidden(None)?;
                self.remove_surface()?;
            }
        }
        // Normal-only assignment: tracing, notification or removal failures
        // preserve the original pending-request value at their throw point.
        self.has_pending_request.store(false, Ordering::Relaxed);
        Ok(changed)
    }
    pub(in crate::native_insets_controller) fn request_show(&self, from_ime: bool, token: Option<&Arc<crate::native_ime_tracker::Token>>)
        -> Result<i32, CallbackFailure> {
        if from_ime { self.client_dump("ImeInsetsSourceConsumer#requestShow")?; }
        self.on_show_requested();
        crate::native_ime_tracker::for_logging()?.on_progress(token.map(Arc::as_ref), 36)?;
        if self.base.control().is_none() {
            self.requested_visible_awaiting_control.store(true, Ordering::Relaxed);
        }
        if from_ime {
            return Ok(0); // Original SHOW_IMMEDIATELY.
        }
        let source_visible = self.base.controller().state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_source_or_default_visible(self.base.id(), IME);
        if source_visible && self.base.control().is_some() { return Ok(0); }
        // getImm is evaluated before Host.getWindowToken, just as for the
        // original receiver expression. Both refer to this same Root/Context.
        let imm = self.imm()?;
        let window = self.base.controller().host().window_token();
        // This private animation path is reached from the Controller's original
        // unsafe hierarchy-owner entry; `imm` and the Controller retain the same
        // actual Root/Context, with no field guard across the View virtual call.
        Ok(if unsafe { imm.request_ime_show(window, token)? } { 1 } else { 2 })
    }
    pub(in crate::native_insets_controller) fn request_hide(&self, from_ime: bool, token: Option<&Arc<crate::native_ime_tracker::Token>>)
        -> Result<(), CallbackFailure> {
        if !from_ime { self.notify_hidden(token)?; }
        let animation_state = self.base.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).animation_state;
        if animation_state == ANIMATION_STATE_SHOW {
            self.has_pending_request.store(true, Ordering::Relaxed);
        }
        Ok(())
    }
    fn notify_hidden(&self, token: Option<&Arc<crate::native_ime_tracker::Token>>)
        -> Result<(), CallbackFailure> {
        // A present control consumes the supplied token for its animation,
        // so the separate IMMS hide notification receives a new real token.
        // The logger's actual issuer (not a token-null substitute) is shared.
        let issued = if token.is_none() || self.base.control().is_some() {
            Some(crate::native_ime_tracker::for_logging()?.on_request_hide(None,
                native_process_uid::my_uid(), 2, 28)?)
        } else { None };
        let token = issued.as_ref().or(token);
        crate::native_ime_tracker::for_logging()?.on_progress(token.map(Arc::as_ref), 38)?;
        let imm = self.imm()?;
        let window = self.base.controller().host().window_token();
        // The same private Controller-owner path and whole Root/IMM sources as
        // request_show; this does not expose a safe any-thread View operation.
        unsafe { imm.notify_ime_hidden(window, token)?; }
        self.requested_visible_awaiting_control.store(false, Ordering::Relaxed);
        native_trace_client::async_trace_end(8, Some("IC.hideRequestFromApi"), 0);
        Ok(())
    }
    pub(in crate::native_insets_controller) fn set_control(&self, actual: &Consumer,
        control: Option<Arc<InsetsSourceControl>>, show: &mut i32, hide: &mut i32)
        -> Result<bool, CallbackFailure> {
        self.client_dump("ImeInsetsSourceConsumer#setControl")?;
        let has_control = control.is_some();
        if !self.base.set_control(actual, control, show, hide)? { return Ok(false); }
        if !has_control && !self.requested_visible_awaiting_control.load(Ordering::Relaxed) {
            self.base.controller().set_requested_visible_types(0, IME);
            self.remove_surface()?;
        }
        if has_control { self.requested_visible_awaiting_control.store(false, Ordering::Relaxed); }
        Ok(true)
    }
    pub(in crate::native_insets_controller) fn remove_surface(&self) -> Result<(), CallbackFailure> {
        let window = self.base.controller().host().window_token();
        if let Some(window) = window { self.imm()?.remove_ime_surface(Some(window))?; }
        Ok(())
    }
    pub(in crate::native_insets_controller) fn on_perceptible(&self, perceptible: bool) -> Result<(), CallbackFailure> {
        // The original superclass onPerceptible is empty, before this getter.
        let window = self.base.controller().host().window_token();
        if let Some(window) = window { self.imm()?.report_perceptible(Some(window), perceptible)?; }
        Ok(())
    }
    pub(in crate::native_insets_controller) fn on_window_focus_gained(&self, controller: &Arc<InsetsController>,
        _has_view_focus: bool) -> Result<(), CallbackFailure> {
        // The actual consumer's superclass body is run by Controller immediately
        // before this subclass body, using this same superclass allocation.
        self.imm()?.register_ime_consumer(Some(controller.rooted_ime_consumer()?))?;
        if controller.requested_visible_types() & IME != 0 && self.base.control().is_none() {
            self.requested_visible_awaiting_control.store(true, Ordering::Relaxed);
        }
        Ok(())
    }
    pub(in crate::native_insets_controller) fn on_window_focus_lost(&self, controller: &Arc<InsetsController>)
        -> Result<(), CallbackFailure> {
        // Original getImm() receiver precedes the same-this registration
        // argument, including a failure while completing its outward source.
        let imm = self.imm()?;
        let consumer = controller.rooted_ime_consumer()?;
        imm.unregister_ime_consumer(Some(consumer.as_ref()))?;
        self.requested_visible_awaiting_control.store(false, Ordering::Relaxed);
        Ok(())
    }
    fn on_show_requested(&self) {
        let animation_state = self.base.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).animation_state;
        if animation_state == ANIMATION_STATE_HIDE {
            self.has_pending_request.store(true, Ordering::Relaxed);
        }
    }
}

/// Outward lease of the same actual IME consumer kept by the original IMM.
/// Neither this capability nor the native weak resident back-edge duplicates
/// the original consumer's animation/control/pending fields or its identity.
pub(in crate::native_insets_controller) struct RootedImeConsumer {
    consumer: Arc<Consumer>,
    _controller: Arc<InsetsController>,
    _source: SourceLease,
}
impl RootedImeConsumer {
    pub(in crate::native_insets_controller) fn new(consumer: Arc<Consumer>, controller: Arc<InsetsController>, source: SourceLease) -> Self {
        Self { consumer, _controller: controller, _source: source }
    }
}
impl ImeConsumer for RootedImeConsumer {
    fn same_consumer(&self, other: &dyn ImeConsumer) -> bool {
        other.as_any().downcast_ref::<Self>()
            .map_or(false, |other| Arc::ptr_eq(&self.consumer, &other.consumer))
    }
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn on_show_requested(&self) {
        let Consumer::Ime(ime) = self.consumer.as_ref() else {
            unreachable!("original IMM registers only its same IME consumer")
        };
        ime.on_show_requested();
    }
}
