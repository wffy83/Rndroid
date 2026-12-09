// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original public InsetsController visibility requests and their token-aware dispatch.
#[cfg(native_framework_libcore)]
use crate::{native_process_uid, native_trace_client};
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_insets_controller::{InsetsController, Consumer, IME, ANIMATION_TYPE_NONE, ANIMATION_TYPE_USER};
use native_handler_runtime::CallbackFailure;
use crate::native_ime_tracker::Token;
use std::sync::Arc;

const ORIGIN_CLIENT_SHOW_SOFT_INPUT: i32 = 1;
const ORIGIN_CLIENT_HIDE_SOFT_INPUT: i32 = 2;
const SHOW_SOFT_INPUT_BY_INSETS_API: i32 = 26;
const HIDE_SOFT_INPUT_BY_INSETS_API: i32 = 28;

impl InsetsController {
    /// Original public show overload, before its testing/internal overload.
    /// The reached status/navigation path does not manufacture an IME token.
    /// # Safety
    /// Same actual Root/main owner and complete component/image retained.
    pub unsafe fn show_from_api(self: &Arc<Self>, types: i32) -> Result<(), CallbackFailure> {
        let token = if types & IME != 0 {
            Some(crate::native_ime_tracker::for_logging()?.on_request_show(
                None, native_process_uid::my_uid(), ORIGIN_CLIENT_SHOW_SOFT_INPUT,
                SHOW_SOFT_INPUT_BY_INSETS_API,
            )?)
        } else {
            None
        };
        self.show(types, false, token)
    }
    /// Original public hide overload. Its IME token belongs to this request.
    /// # Safety
    /// Same actual Root/main owner and complete component/image retained.
    pub unsafe fn hide_from_api(self: &Arc<Self>, types: i32) -> Result<(), CallbackFailure> {
        let token = if types & IME != 0 {
            Some(crate::native_ime_tracker::for_logging()?.on_request_hide(
                None, native_process_uid::my_uid(), ORIGIN_CLIENT_HIDE_SOFT_INPUT,
                HIDE_SOFT_INPUT_BY_INSETS_API,
            )?)
        } else {
            None
        };
        self.hide(types, false, token)
    }
    /// Original current-token show invoked by the same Root's H.
    /// # Safety
    /// Same original main owner; the whole Root/component/image remains rooted.
    pub unsafe fn show(self: &Arc<Self>, types: i32, from_ime: bool,
        stats_token: Option<Arc<Token>>) -> Result<(), CallbackFailure> {
        if types & IME != 0 {
            native_log_println::println(3, &"InsetsController".to_utf16_vec(),
                &format!("show(ime(), fromIme={from_ime})").to_utf16_vec());
        }
        if from_ime {
            self.dump_client("InsetsController#show")?;
            end("IC.showRequestFromApiToImeReady");
            begin("IC.showRequestFromIme");
        } else {
            begin("IC.showRequestFromApi");
            begin("IC.showRequestFromApiToImeReady");
        }
        if from_ime && self.animations.has_pending_control_request() {
            if types & IME != 0 { crate::native_ime_tracker_metrics::for_latency()?.on_shown(stats_token.as_deref())?; }
            self.animations.handle_pending_control_request(stats_token)?;
            return Ok(());
        }
        let mut types_ready = 0;
        let ime = self.ime_source_consumer.get().expect("original final IME consumer");
        let ime_visible = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_source_or_default_visible(ime.id(), IME);
        for shift in 0..10 {
            let kind = 1 << shift;
            if types & kind == 0 { continue; }
            let animation_type = self.animation_type(kind);
            let requested_visible = self.requested_visible_types() & kind != 0;
            let is_ime = kind == IME;
            if (requested_visible && (!is_ime || ime_visible) && animation_type == ANIMATION_TYPE_NONE)
                || animation_type == 0 {
                if is_ime { crate::native_ime_tracker::for_logging()?.on_cancelled(stats_token.as_deref(), 32)?; }
                continue;
            }
            if from_ime && animation_type == ANIMATION_TYPE_USER {
                if is_ime { crate::native_ime_tracker::for_logging()?.on_failed(stats_token.as_deref(), 32)?; }
                continue;
            }
            if is_ime { crate::native_ime_tracker::for_logging()?.on_progress(stats_token.as_deref(), 32)?; }
            types_ready |= kind;
        }
        if from_ime && types_ready & IME != 0 {
            crate::native_ime_tracker_metrics::for_latency()?.on_shown(stats_token.as_deref())?;
        }
        self.animations.apply_animation(types_ready, true, from_ime, stats_token)
    }
    /// Original current-token hide; pending requests remain the same object as
    /// their mask is narrowed, including reentrant abort/listener failures.
    /// # Safety
    /// Same original main owner and retained complete Root/component/image.
    pub unsafe fn hide(self: &Arc<Self>, types: i32, from_ime: bool,
        stats_token: Option<Arc<Token>>) -> Result<(), CallbackFailure> {
        if from_ime {
            self.dump_client("InsetsController#hide")?;
            begin("IC.hideRequestFromIme");
        } else { begin("IC.hideRequestFromApi"); }
        let mut types_ready = 0;
        let mut ime_requested_hidden = false;
        let had_pending = self.animations.has_pending_control_request();
        for shift in 0..10 {
            let kind = 1 << shift;
            if types & kind == 0 { continue; }
            let animation_type = self.animation_type(kind);
            let requested_visible = self.requested_visible_types() & kind != 0;
            let is_ime = kind == IME;
            if !requested_visible {
                if let Some(pending) = self.animations.pending_control_request() {
                    let no_types = {
                        let mut pending_types = pending.types.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        *pending_types &= !kind;
                        *pending_types == 0
                    };
                    if no_types { self.animations.abort_pending_ime_control_request()?; }
                }
            }
            if is_ime && !requested_visible && animation_type == ANIMATION_TYPE_NONE {
                ime_requested_hidden = true;
                let ime = self.ime_source_consumer.get().expect("original final IME consumer");
                let Consumer::Ime(ime) = ime.as_ref() else { unreachable!("same original IME subclass") };
                if had_pending || ime.is_requested_visible_awaiting_control() {
                    ime.request_hide(from_ime, stats_token.as_ref())?;
                }
            }
            if (!requested_visible && animation_type == ANIMATION_TYPE_NONE) || animation_type == 1 {
                if is_ime { crate::native_ime_tracker::for_logging()?.on_cancelled(stats_token.as_deref(), 32)?; }
                continue;
            }
            if is_ime { crate::native_ime_tracker::for_logging()?.on_progress(stats_token.as_deref(), 32)?; }
            types_ready |= kind;
        }
        if ime_requested_hidden && self.animations.has_pending_control_request() {
            self.animations.handle_pending_control_request(stats_token.clone())?;
            self.ime_source_consumer.get().expect("original final IME consumer").remove_surface()?;
        }
        self.animations.apply_animation(types_ready, false, from_ime, stats_token)
    }
    fn dump_client(&self, where_: &str) -> Result<(), CallbackFailure> {
        let tracing = crate::native_ime_tracing::get_instance()?;
        let imm = self.host.input_method_manager()?;
        tracing.trigger_client_dump(Some(&where_.to_utf16_vec()),
            imm.as_deref().map(|imm| imm as &dyn crate::native_ime_tracing::ClientDump), None)
    }
}
fn begin(name: &str) { native_trace_client::async_trace_begin(1 << 3, Some(name), 0); }
fn end(name: &str) { native_trace_client::async_trace_end(1 << 3, Some(name), 0); }
