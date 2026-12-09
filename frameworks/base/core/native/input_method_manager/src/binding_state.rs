// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BindState and waiting-bind/unbind consumers on the same IMM/mH.
//! A returned non-null session retains its genuine typed session Invoker.
use crate::native_input_method_manager::InputMethodManager;
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder, Strong};
use native_handler_runtime::{CallbackFailure, Handler};
use crate::native_input_bind_result::InputBindResult;
use crate::native_input_method_session::IInputMethodSession;
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex};

// Same original IInputMethodSessionInvoker class monitor and sole lazy async
// emulation Handler. The thread is created only for an actual local interface.
static BINDER_EMULATION_MONITOR: ReentrantMutex<()> = ReentrantMutex::new(());
static BINDER_EMULATION_HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

fn unpaired(body: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, body))
}
// Original wrappers' final fields. Null constructs neither wrapper nor Handler.
#[allow(dead_code)]
pub(in crate::native_input_method_manager) struct SessionInvoker {
    target: Strong<dyn IInputMethodSession>, custom_handler: Option<Handler>,
}
enum SessionCall {
    UpdateExtractedText(i32, Arc<crate::native_editor_info::extracted_text::ExtractedText>),
    FinishInput,
    UpdateSelection { old: [i32; 2], new: [i32; 2], candidates: [i32; 2] },
    ViewClicked(bool),
}
impl SessionInvoker {
    pub(super) fn update_extracted_text(self: &Arc<Self>, token: i32,
        text: Arc<crate::native_editor_info::extracted_text::ExtractedText>) -> Result<(), CallbackFailure> {
        self.invoke(SessionCall::UpdateExtractedText(token, text))
    }
    fn create_or_null(session: Option<Strong<dyn IInputMethodSession>>)
        -> Result<Option<Arc<Self>>, CallbackFailure> {
        let custom_handler = if session.as_ref().map_or(false, |session| !session.is_proxy()) {
            let _monitor = BINDER_EMULATION_MONITOR.lock();
            let current = BINDER_EMULATION_HANDLER.lock().unwrap_or_else(|e| e.into_inner()).clone();
            match current {
                Some(handler) => Some(handler),
                None => {
                    let thread = crate::native_handler_thread_internal::HandlerThread::construct("IMM.binder-emu", 0)
                        .map_err(native_handler_runtime::callback_failure_from_io)?;
                    thread.start_constructed().map_err(native_handler_runtime::callback_failure_from_io)?;
                    let queue = thread.looper_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let handler = queue.create_handler(true, false);
                    // Same original normal-only class publication, after getLooper/createAsync.
                    *BINDER_EMULATION_HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(handler.clone());
                    Some(handler)
                },
            }
        } else { None };
        Ok(session.map(|target| Arc::new(Self { target, custom_handler })))
    }

    pub(super) fn finish_input(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.invoke(SessionCall::FinishInput)
    }

    pub(super) fn update_selection(self: &Arc<Self>, old: [i32; 2], new: [i32; 2],
        candidates: [i32; 2]) -> Result<(), CallbackFailure> {
        self.invoke(SessionCall::UpdateSelection { old, new, candidates })
    }

    pub(super) fn view_clicked(self: &Arc<Self>, focus_changed: bool) -> Result<(), CallbackFailure> {
        self.invoke(SessionCall::ViewClicked(focus_changed))
    }

    fn invoke(self: &Arc<Self>, call: SessionCall) -> Result<(), CallbackFailure> {
        let Some(handler) = self.custom_handler.as_ref() else { return self.invoke_direct(call); };
        use crate::native_handler_runtime_owner::{CallbackToken, HandlerError, MessageOptions, TypedEventDispatcher};
        struct LocalCall(Arc<SessionInvoker>);
        impl TypedEventDispatcher<SessionCall> for LocalCall {
            fn dispatch(&self, _: SessionCall) { unreachable!("original fallible session callback"); }
            fn try_dispatch(&self, call: SessionCall) -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
                self.0.invoke_direct(call).map_err(|failure| unsafe {
                    crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(failure.into_owned_handle())
                })
            }
        }
        let handler = unsafe { crate::native_handler_runtime_owner::handler_from_owned_native_handle(
            handler.clone().into_owned_native_handle()) };
        match handler.typed(Arc::new(LocalCall(self.clone()))).send(call,
            MessageOptions { callback_token: Some(CallbackToken::new()), ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(unsafe {
                CallbackFailure::from_owned_handle(failure.into_owned_runtime_handle())
            }),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn invoke_direct(&self, call: SessionCall) -> Result<(), CallbackFailure> {
        let result = match call {
            SessionCall::UpdateExtractedText(token, text) => self.target.update_extracted_text(token, Some(text)),
            SessionCall::FinishInput => self.target.finish_input(),
            SessionCall::UpdateSelection { old, new, candidates } =>
                self.target.update_selection(old, new, candidates),
            SessionCall::ViewClicked(changed) => self.target.view_clicked(changed),
        };
        match result {
            Err(failure) if native_binder_death::is_remote_callback_failure(&failure) => {
                let original = native_throwable_sdk::borrowed_readout(&failure)
                    .ok_or_else(|| unpaired("IInputMethodSessionInvoker RemoteException readout"))?;
                unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
                    &"IInputMethodSessionInvoker".to_utf16_vec(), &"IME died".to_utf16_vec(), original) }
                    .map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
            }
            result => result,
        }
    }
}
#[allow(dead_code)]
pub(in crate::native_input_method_manager) struct AccessibilitySessionInvoker { target: SpIBinder, custom_handler: Option<Handler> }
impl AccessibilitySessionInvoker {
    pub(super) fn create_or_null(session: Option<SpIBinder>)
        -> Result<Option<Arc<Self>>, CallbackFailure> {
        if session.is_none() { return Ok(None); }
        Err(unpaired("IMM actual non-null accessibility-session Invoker/Handler constructor"))
    }
}
#[allow(dead_code)]
pub(in crate::native_input_method_manager) struct BindState {
    pub(in crate::native_input_method_manager) method: Option<Arc<SessionInvoker>>,
    pub(in crate::native_input_method_manager) sequence: i32,
    pub(super) id: Option<Vec<u16>>,
    is_input_method_suppressing_spell_checker: bool,
}
impl BindState {
    pub(super) fn from_result(result: &InputBindResult) -> Result<Arc<Self>, CallbackFailure> {
        let method = SessionInvoker::create_or_null(result.method.clone())?;
        Ok(Arc::new(Self { method, sequence: result.sequence, id: result.id.clone(),
            is_input_method_suppressing_spell_checker: result.is_input_method_suppressing_spell_checker }))
    }
}
impl InputMethodManager {
    /// Original isInputMethodSuppressingSpellChecker: read this actual IMM's
    /// current binding under the original mH monitor; absence means false.
    /// No service call, session creation, binding replacement or cached guess.
    pub fn is_input_method_suppressing_spell_checker(&self) -> bool {
        let _monitor = self.h_monitor.lock();
        let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        fields.cur_bind_state.as_ref().map_or(false, |state|
            state.is_input_method_suppressing_spell_checker)
    }

    pub(in crate::native_input_method_manager) fn handle_report_fullscreen_mode(&self, fullscreen: bool)
        -> Result<(), CallbackFailure> {
        let connection = {
            let _monitor = self.h_monitor.lock();
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.fullscreen_mode != fullscreen && fields.served_input_connection.is_some() {
                let connection = fields.served_input_connection.clone();
                fields.fullscreen_mode = fullscreen;
                connection
            } else { None }
        };
        if let Some(connection) = connection {
            connection.dispatch_report_fullscreen_mode(fullscreen)?;
        }
        Ok(())
    }
    pub(in crate::native_input_method_manager) unsafe fn handle_bind_method(&self, result: Option<&InputBindResult>)
        -> Result<(), CallbackFailure> {
        {
            let _monitor = self.h_monitor.lock();
            let sequence = self.fields.lock().unwrap_or_else(|e| e.into_inner())
                .cur_bind_state.as_ref().map_or(-1, |state| state.sequence);
            // Original captures getBindSequenceLocked before dereferencing res.
            let result = result.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if sequence < 0 || sequence != result.sequence {
                crate::native_log_output::warning_record(crate::native_log_output::MAIN, "InputMethodManager",
                    &format!("Ignoring onBind: cur seq={sequence}, given seq={}", result.sequence));
                if let Some(channel) = &result.channel {
                    let current = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_channel.clone();
                    // This original stale callback compares object identity, NOT channel token.
                    if !current.as_ref().map_or(false, |current| Arc::ptr_eq(current, channel)) {
                        channel.dispose();
                    }
                }
                return Ok(());
            }
            self.fields.lock().unwrap_or_else(|e| e.into_inner())
                .request_update_cursor_anchor_info_monitor_mode = 0;
            self.update_input_channel_locked(result.channel.clone())?;
            let state = BindState::from_result(result)?;
            let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_bind_state.replace(state);
            drop(retired);
            if result.matrix_values().is_some() {
                return Err(unpaired("IMM actual received display Matrix constructor"));
            }
            let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner())
                .virtual_display_to_screen_matrix.take();
            drop(retired);
        }
        // Original calls startInputInner after releasing mH and ignores its Boolean.
        self.start_input_inner(6, None, 0, 0, 0).map(|_| ())
    }
    pub(super) unsafe fn update_input_channel_locked(&self,
        channel: Option<Arc<crate::native_framework_input_channel::InputChannel>>) -> Result<(), CallbackFailure> {
        let current = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_channel.clone();
        let same = match (&current, &channel) {
            (None, None) => true,
            (Some(current), Some(channel)) => Arc::ptr_eq(current, channel) || current.token() == channel.token(),
            _ => false,
        };
        if same { return Ok(()); }
        let has_sender = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_sender.is_some();
        if has_sender {
            self.flush_pending_input_events_locked()?;
            let sender = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_sender.take();
            drop(sender);
        }
        if let Some(current) = current { current.dispose(); }
        let retired = std::mem::replace(&mut self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_channel, channel);
        drop(retired);
        Ok(())
    }
    pub(in crate::native_input_method_manager) unsafe fn handle_unbind_method(&self, sequence: i32, _: i32) -> Result<(), CallbackFailure> {
        let start_input = {
            let _monitor = self.h_monitor.lock();
            let current_sequence = self.fields.lock().unwrap_or_else(|e| e.into_inner())
                .cur_bind_state.as_ref().map_or(-1, |state| state.sequence);
            if current_sequence != sequence { return Ok(()); }
            let retired = std::mem::take(&mut self.fields.lock().unwrap_or_else(|e| e.into_inner()).accessibility_sessions);
            drop(retired);
            self.clear_connection_locked()?;
            self.update_input_channel_locked(None)?;
            let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_bind_state.take();
            drop(retired);
            let served = {
                let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                if fields.cur_root_view.is_some() { fields.served_view.clone() } else { None }
            };
            if served.map_or(false, |served| served.view().is_focused()) {
                self.fields.lock().unwrap_or_else(|e| e.into_inner()).served_connecting = true;
            }
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).active
        };
        if start_input { self.start_input_inner(7, None, 0, 0, 0)?; }
        Ok(())
    }
}
