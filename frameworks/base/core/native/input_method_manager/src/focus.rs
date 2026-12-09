// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DelegateImpl focus/checkFocus and actual non-editor startInput.
//! State is the same display IMM/mH; an editor/connection producer never becomes
//! a synthesized null connection or successful omitted Binder call.
#[cfg(native_framework_libcore)]
use crate::{native_process_uid, native_trace_client};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_input_method_manager::{global_invoker, InputMethodManager, InputMethodRoot,
    OPTIMIZE_NONEDITABLE_VIEWS, remote_input_connection::RemoteInputConnection};
use native_handler_runtime::{CallbackFailure, CallbackToken};
use crate::native_input_method_manager_interface::StartInputRequest;
use crate::native_view::{QueuedActionRoot, QueuedViewAction, ViewReference};
use std::sync::{Arc, Weak, atomic::Ordering};

struct RestoreInteractiveFocus {
    same: Weak<RestoreInteractiveFocus>,
    owner: Arc<InputMethodManager>,
    root: Arc<dyn InputMethodRoot>,
    token: CallbackToken,
}

impl QueuedViewAction for RestoreInteractiveFocus {
    fn callback_token(&self) -> CallbackToken { self.token }
    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>, CallbackFailure> {
        let runnable = self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Some(QueuedActionRoot::new(runnable, None)))
    }
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        {
            let _monitor = self.owner.h_monitor.lock();
            let current = self.owner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .cur_root_view.clone();
            if !same_root(current.as_deref(), Some(&self.root.root_reference())) { return Ok(()); }
        }
        let view = self.root.root_view()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let focused = view.find_focus()?;
        self.owner.on_view_focus_changed_internal(focused.as_ref(), focused.is_some())
    }
}

/// The original startInputInner lambda rescheduled onto the served view's thread.
struct RescheduledStartInput {
    same: Weak<RescheduledStartInput>,
    owner: Arc<InputMethodManager>,
    reason: i32,
    token: CallbackToken,
}

impl QueuedViewAction for RescheduledStartInput {
    fn callback_token(&self) -> CallbackToken { self.token }
    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>, CallbackFailure> {
        let runnable = self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Some(QueuedActionRoot::new(runnable, None)))
    }
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        self.owner.start_input_on_window_focus_gain_internal(self.reason, None, 0, 0, 0).map(|_| ())
    }
}

// Original ViewFocusParameterInfo: retained nullable same EditorInfo, not a
// reconstructed projection or a second mutable focus policy/cache.
#[derive(Clone)]
pub(in crate::native_input_method_manager) struct ViewFocusParameters {
    pub editor: Option<Arc<crate::native_editor_info::EditorInfo>>,
    pub flags: i32, pub reason: i32, pub soft_mode: i32, pub window_flags: i32,
}
impl ViewFocusParameters {
    fn same_as(&self, editor: Option<&Arc<crate::native_editor_info::EditorInfo>>,
        flags: i32, reason: i32, soft_mode: i32, window_flags: i32) -> Result<bool, CallbackFailure> {
        if self.flags != flags || self.reason != reason || self.soft_mode != soft_mode
            || self.window_flags != window_flags { return Ok(false); }
        match (self.editor.as_ref(), editor) {
            (None, None) => Ok(true),
            (Some(previous), Some(current)) if Arc::ptr_eq(previous, current) => Ok(true),
            (Some(previous), current) => previous.kindof_equals(current.map(Arc::as_ref)),
            (None, Some(_)) => Ok(false),
        }
    }
}
fn unpaired(body: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, body))
}
fn same_view(left: Option<&ViewReference>, right: Option<&ViewReference>) -> bool {
    match (left, right) { (None, None) => true, (Some(left), Some(right)) => left.same_instance(right), _ => false }
}
fn same_root(left: Option<&dyn InputMethodRoot>, right: Option<&crate::native_view_root_impl::ViewRootReference>) -> bool {
    match (left, right) { (None, None) => true, (Some(left), Some(right)) => left.root_reference().same_instance(right), _ => false }
}

impl InputMethodManager {
    /// Original isActive(View): nullable-view fallback precedes checkFocus,
    /// then SAME mH monitor covers served/proxy and current EditorInfo reads.
    /// # Safety
    /// Actual original View/Root/context and this same cached IMM stay rooted
    /// through virtual calls, errors and final foreign release RETURN.
    pub unsafe fn is_active_view(&self,view:Option<&ViewReference>)->Result<bool,CallbackFailure>{
        if let Some(view)=view{if let Some(fallback)=self.fallback_for_view(view)?{return fallback.is_active_view(Some(view));}}
        self.check_focus()?;let _original_monitor=self.h_monitor.lock();
        if !self.has_served_view_locked(view)?{return Ok(false);}
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_editor_info.is_some())
    }
    /// Original restartInput(View). An unserved real cold view returns before
    /// the servedConnecting store or any startInput service work.
    /// # Safety
    /// Same hierarchy/IMM owner and complete source through this call/RETURN.
    pub unsafe fn restart_input(&self,view:Option<&ViewReference>)->Result<(),CallbackFailure>{
        if let Some(view)=view{if let Some(fallback)=self.fallback_for_view(view)?{return fallback.restart_input(Some(view));}}
        self.check_focus()?;{
            let _original_monitor=self.h_monitor.lock();
            if !self.has_served_view_locked(view)?{return Ok(());}
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).served_connecting=true;
        }
        self.start_input_inner(4,None,0,0,0).map(|_|())
    }
    unsafe fn has_served_view_locked(&self,view:Option<&ViewReference>)->Result<bool,CallbackFailure>{
        let served={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.cur_root_view.is_some(){fields.served_view.clone()}else{None}};
        if same_view(served.as_ref(),view){return Ok(true);}
        match served { Some(served) => served.allocation()?.check_input_connection_proxy(view), None => Ok(false) }
    }

    /// Original TextView click notification to the active input-method session.
    /// # Safety
    /// The caller keeps the complete original View/Context and IMM source alive.
    pub unsafe fn view_clicked(&self, view: &ViewReference) -> Result<(), CallbackFailure> {
        if let Some(fallback) = self.fallback_for_view(view)? {
            return fallback.view_clicked(view);
        }
        let focus_changed = {
            let _monitor = self.h_monitor.lock();
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.cur_root_view.is_some()
                && !same_view(fields.served_view.as_ref(), fields.next_served_view.as_ref())
        };
        self.check_focus()?;
        let _monitor = self.h_monitor.lock();
        if !self.has_served_view_locked(Some(view))? { return Ok(()); }
        let session = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.current_editor_info.is_none() { return Ok(()); }
            fields.cur_bind_state.as_ref().and_then(|state| state.method.clone())
        };
        if let Some(session) = session { session.view_clicked(focus_changed)?; }
        Ok(())
    }

    /// Original view-scoped implicit keyboard request using the served editor.
    /// # Safety
    /// Invoke on the View hierarchy owner with this same View and IMM retained.
    pub unsafe fn show_soft_input(&self, view: &ViewReference, flags: i32)
        -> Result<bool, CallbackFailure> {
        if let Some(fallback) = self.fallback_for_view(view)? {
            return fallback.show_soft_input(view, flags);
        }
        const SHOW_SOFT_INPUT: i32 = 1;
        const ORIGIN_CLIENT_SHOW: i32 = 1;
        const PHASE_CLIENT_VIEW_SERVED: i32 = 1;
        let tracker = crate::native_ime_tracker::for_logging()?;
        let token = tracker.on_request_show(None, native_process_uid::my_uid(), ORIGIN_CLIENT_SHOW, SHOW_SOFT_INPUT)?;
        crate::native_ime_tracker_metrics::for_latency()?.on_request_show(
            Some(token.as_ref()), ORIGIN_CLIENT_SHOW, SHOW_SOFT_INPUT)?;
        crate::native_ime_tracing::get_instance()?.trigger_client_dump(Some(&
            "InputMethodManager#showSoftInput".to_utf16_vec()), Some(self), None)?;
        self.check_focus()?;
        let _monitor = self.h_monitor.lock();
        if !self.has_served_view_locked(Some(view))? {
            tracker.on_failed(Some(token.as_ref()), PHASE_CLIENT_VIEW_SERVED)?;
            crate::native_ime_tracker_metrics::for_latency()?.on_show_failed(Some(token.as_ref()), PHASE_CLIENT_VIEW_SERVED)?;
            return Ok(false);
        }
        tracker.on_progress(Some(token.as_ref()), PHASE_CLIENT_VIEW_SERVED)?;
        self.dispatch_show_requested()?;
        let root = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .cur_root_view.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let window = view.view().get_window_token()?;
        let client = InputMethodManager::client_binder(&self.same.upgrade().expect("live IMM"))?;
        global_invoker::show_soft_input(Some(client), window, Some(&token), flags,
            root.last_click_tool_type(), None, SHOW_SOFT_INPUT)
    }

    fn dispatch_show_requested(&self) -> Result<(), CallbackFailure> {
        use native_handler_runtime::{HandlerError, MessageOptions, TypedEventDispatcher};
        struct ShowRequested(Arc<InputMethodManager>);
        impl TypedEventDispatcher<()> for ShowRequested {
            fn dispatch(&self, (): ()) { self.0.on_show_requested(); }
        }
        if self.handler().is_current_thread() {
            self.on_show_requested();
            return Ok(());
        }
        let same = self.same.upgrade().expect("live IMM handler");
        match same.outward_handler().typed(Arc::new(ShowRequested(same))).send((),
            MessageOptions { what: 31, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn on_show_requested(&self) {
        let _monitor = self.h_monitor.lock();
        let consumer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ime_insets_consumer.clone();
        if let Some(consumer) = consumer { consumer.on_show_requested(); }
    }

    /// Reports an extract through this View's actual IME session.
    /// # Safety
    /// The original View, Context and IMM remain rooted through synchronous dispatch.
    pub(crate) unsafe fn update_extracted_text(&self, view: &ViewReference, token: i32,
        text: Arc<crate::native_editor_info::extracted_text::ExtractedText>) -> Result<(), CallbackFailure> {
        if let Some(fallback) = self.fallback_for_view(view)? {
            return fallback.update_extracted_text(view, token, text);
        }
        self.check_focus()?;
        let _monitor = self.h_monitor.lock();
        if !self.has_served_view_locked(Some(view))? { return Ok(()); }
        let session = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .cur_bind_state.as_ref().and_then(|state| state.method.clone());
        if let Some(session) = session { session.update_extracted_text(token, text)?; }
        Ok(())
    }

    /// Sends changed selection and composing bounds to this View's actual IME session.
    /// # Safety
    /// Retain the same hierarchy and original View/IMM source throughout dispatch.
    pub unsafe fn update_selection(&self, view: &ViewReference, selection: [i32; 2],
        candidates: [i32; 2]) -> Result<(), CallbackFailure> {
        if let Some(fallback) = self.fallback_for_view(view)? {
            return fallback.update_selection(view, selection, candidates);
        }
        self.check_focus()?;
        let _original_monitor = self.h_monitor.lock();
        if !self.has_served_view_locked(Some(view))? { return Ok(()); }
        let (session, previous, has_accessibility) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.current_editor_info.is_none()
                || fields.served_input_connection.as_ref().is_some_and(|c| c.has_pending_invalidation())
                || (fields.cursor_selection == selection && fields.cursor_candidates == candidates) {
                return Ok(());
            }
            let session = fields.cur_bind_state.as_ref().and_then(|bind| bind.method.clone());
            (session, fields.cursor_selection, !fields.accessibility_sessions.is_empty())
        };
        let Some(session) = session else { return Ok(()); };
        session.update_selection(previous, selection, candidates)?;
        if has_accessibility {
            return Err(unpaired("actual accessibility input session selection callback"));
        }
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.cursor_selection = selection;
        fields.cursor_candidates = candidates;
        Ok(())
    }
    /// Original two-argument hide delegates with null ResultReceiver/reason 4.
    /// The tracker/latency/tracing prefix executes even with no served View.
    /// # Safety
    /// Retain this same cached IMM and original hierarchy leases through calls
    /// and any returned failure; mH remains the original reentrant monitor.
    pub unsafe fn hide_soft_input_from_window(&self, window: Option<binder::SpIBinder>,
        flags: i32) -> Result<bool, CallbackFailure> {
        let issued = crate::native_ime_tracker::for_logging()?.on_request_hide(None,
            native_process_uid::my_uid(), 2, 4)?;
        let token = Some(issued.as_ref());
        crate::native_ime_tracker_metrics::for_latency()?.on_request_hide(token, 2, 4)?;
        crate::native_ime_tracing::get_instance()?.trigger_client_dump(Some(&
            "InputMethodManager#hideSoftInputFromWindow".to_utf16_vec()),
            Some(self), None)?;
        self.check_focus()?;
        let _original_monitor = self.h_monitor.lock();
        let served = {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if fields.cur_root_view.is_some() { fields.served_view.clone() } else { None }
        };
        let mismatch = match served {
            None => true,
            Some(served) => served.view().get_window_token()?.as_ref() != window.as_ref(),
        };
        if mismatch {
            crate::native_ime_tracker::for_logging()?.on_failed(token, 1)?;
            crate::native_ime_tracker_metrics::for_latency()?.on_hide_failed(token, 1)?;
            return Ok(false);
        }
        crate::native_ime_tracker::for_logging()?.on_progress(token, 1)?;
        let client = InputMethodManager::client_binder(&self.same.upgrade().expect("same active IMM"))?;
        global_invoker::hide_soft_input(Some(client), window, Some(&issued), flags, None, 4)
    }
    /// Original Editor lookup's synchronized isFullscreenMode field read.
    pub fn is_fullscreen_mode(&self) -> bool {
        let _original_monitor = self.h_monitor.lock();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fullscreen_mode
    }

    /// Routes a key from an IME to the target or currently served View's Root.
    /// # Safety
    /// The original connection owner retains the supplied target and complete
    /// hierarchy through the display lookup and dispatch.
    pub unsafe fn dispatch_key_event_from_input_method(
        &self,
        target: Option<&ViewReference>,
        event: Option<Arc<crate::native_key_event::KeyEvent>>,
    ) -> Result<(), CallbackFailure> {
        if let Some(target) = target {
            if let Some(fallback) = self.fallback_for_view(target)? {
                return fallback.dispatch_key_event_from_input_method(Some(target), event);
            }
        }
        let _monitor = self.h_monitor.lock();
        let mut root = target.map(|view| view.view().get_view_root_impl()).transpose()?.flatten();
        if root.is_none() {
            let served = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if fields.cur_root_view.is_some() { fields.served_view.clone() } else { None }
            };
            if let Some(served) = served {
                root = served.view().get_view_root_impl()?;
            }
        }
        if let Some(root) = root {
            root.dispatch_key_from_ime(event)?;
        }
        Ok(())
    }

    /// Original invalidateInput's same-Root fallback precedes the mH monitor;
    /// detached Views and the same display are normal, distinct short circuits.
    /// # Safety
    /// The actual View/component and this cached IMM are held on their original
    /// owner through virtual getters, logging and the returned failure release.
    pub unsafe fn invalidate_input(&self, view: Option<&ViewReference>) -> Result<(), CallbackFailure> {
        let view = view.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(fallback) = self.fallback_for_view(view)? {
            return fallback.invalidate_input(Some(view));
        }
        let _original_monitor = self.h_monitor.lock();
        let connection = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .served_input_connection.clone();
        let Some(_connection) = connection else { return Ok(()); };
        let served = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.cur_root_view.is_some() { fields.served_view.clone() } else { None }
        };
        if !same_view(served.as_ref(), Some(view)) { return Ok(()); }
        Err(unpaired("same served RemoteInputConnection.scheduleInvalidateInput is unpaired"))
    }

    unsafe fn fallback_for_view(&self, view: &ViewReference)
        -> Result<Option<Arc<InputMethodManager>>, CallbackFailure> {
        let Some(root) = view.view().get_view_root_impl()? else { return Ok(None); };
        let display = root.display_id()?;
        if display == self.display_id() { return Ok(None); }
        let fallback = root.input_method_manager()?.as_ref().map(InputMethodManager::from_reference);
        let Some(fallback) = fallback else {
            // Log.v evaluates the original View.toString even when filtered.
            // No default Object/lease-address formatter or false null result.
            return Err(unpaired("fallback IMM null diagnostic requires original View.toString"));
        };
        if fallback.display_id() != display {
            return Err(unpaired("fallback IMM wrong-display diagnostic requires original View.toString"));
        }
        let message = format!("b/117267690: Display ID mismatch found. ViewRootImpl displayId={display} InputMethodManager displayId={}. Use the right InputMethodManager instance to avoid performance overhead.", self.display_id());
        let throwable = native_throwable_sdk::throwable_message(None)?;
        let result = crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 2,
            &"InputMethodManager".to_utf16_vec(),
            &message.to_utf16_vec(), throwable.readout());
        result.map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
        Ok(Some(fallback))
    }

    /// Original Insets request on the live served View and its window.
    /// # Safety
    /// Invoke on the actual hierarchy/IMM owner, retaining the same complete
    /// Root/View/component/code leases through virtual calls.
    pub unsafe fn request_ime_show(&self, window: Option<binder::SpIBinder>,
        token: Option<&Arc<crate::native_ime_tracker::Token>>) -> Result<bool, CallbackFailure> {
        self.check_focus()?;
        let _original_monitor = self.h_monitor.lock();
        let served = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.cur_root_view.is_some() { fields.served_view.clone() } else { None }
        };
        let mismatch = match served {
            None => true,
            Some(served) => served.view().get_window_token()?.as_ref() != window.as_ref(),
        };
        if mismatch {
            crate::native_ime_tracker::for_logging()?.on_failed(token.map(Arc::as_ref), 37)?;
            return Ok(false);
        }
        crate::native_ime_tracker::for_logging()?.on_progress(token.map(Arc::as_ref), 37)?;
        const SHOW_BY_INSETS: i32 = 26;
        let issued = if token.is_none() {
            Some(crate::native_ime_tracker::for_logging()?.on_request_show(None,
                native_process_uid::my_uid(), 1, SHOW_BY_INSETS)?)
        } else { None };
        let token = token.or(issued.as_ref());
        crate::native_ime_tracing::get_instance()?.trigger_client_dump(Some(&
            "InputMethodManager#showSoftInput".to_utf16_vec()), Some(self), None)?;
        let root = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view.clone();
        let tool_type = root.as_ref().map_or(0, |root| root.last_click_tool_type());
        crate::native_ime_tracker::for_logging()?.on_progress(token.map(Arc::as_ref), 1)?;
        let client = InputMethodManager::client_binder(&self.same.upgrade().expect("same active IMM"))?;
        global_invoker::show_soft_input(Some(client), window, token, 0, tool_type, None, SHOW_BY_INSETS)?;
        Ok(true)
    }

    /// Original hidden notification before the session/root/window gate. Null
    /// token issues a real request; absent session is not inferred from an IME
    /// flag or the non-editor View, but read from the same live BindState.
    /// # Safety
    /// Same original IMM/hierarchy owner and complete Root/component/code roots
    /// through actual getters, tracker callbacks and any returned failure release.
    pub unsafe fn notify_ime_hidden(&self, window: Option<binder::SpIBinder>,
        token: Option<&Arc<crate::native_ime_tracker::Token>>) -> Result<(), CallbackFailure> {
        let issued = if token.is_none() {
            Some(crate::native_ime_tracker::for_logging()?.on_request_hide(None,
                native_process_uid::my_uid(), 2, 28)?)
        } else { None };
        let token = issued.as_ref().or(token);
        crate::native_ime_tracker_metrics::for_latency()?.on_request_hide(token.map(Arc::as_ref), 2, 28)?;
        crate::native_ime_tracing::get_instance()?.trigger_client_dump(Some(&
            "InputMethodManager#notifyImeHidden".to_utf16_vec()),
            Some(self), None)?;
        let _original_monitor = self.h_monitor.lock();
        let has_session = self.fields.lock().unwrap_or_else(|e| e.into_inner())
            .cur_bind_state.as_ref().and_then(|state| state.method.as_ref()).is_some();
        let available = if !has_session { false } else {
            let root = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view.clone();
            match root { None => false, Some(root) => Some(&root.window_token()) == window.as_ref() }
        };
        if !available {
            crate::native_ime_tracker::for_logging()?.on_failed(token.map(Arc::as_ref), 1)?;
            crate::native_ime_tracker_metrics::for_latency()?.on_hide_failed(token.map(Arc::as_ref), 1)?;
            return Ok(());
        }
        crate::native_ime_tracker::for_logging()?.on_progress(token.map(Arc::as_ref), 1)?;
        let client = InputMethodManager::client_binder(&self.same.upgrade().expect("same active IMM"))?;
        global_invoker::hide_soft_input(Some(client), window, token, 0, None, 28).map(|_| ())
    }

    /// # Safety
    /// Run on this same IMM's original hierarchy/main owner, retaining its complete
    /// allocation and the supplied Root/View/component/code leases through calls
    /// and failure release. Escaping messages retain their original H/source leases.
    pub unsafe fn on_pre_window_gained_focus(&self, root: Arc<dyn InputMethodRoot>) -> Result<(), CallbackFailure> {
        let _original_monitor = self.h_monitor.lock();
        self.set_current_root_view_locked(Some(root))?;
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view_window_focused = true;
        Ok(())
    }
    unsafe fn set_current_root_view_locked(&self, root: Option<Arc<dyn InputMethodRoot>>) -> Result<(), CallbackFailure> {
        let previous = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view.clone();
        self.ime_dispatcher.switch_root_view(previous.as_deref(), root.as_deref())?;
        let retired = std::mem::replace(&mut self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view, root);
        drop(retired);
        Ok(())
    }
    /// # Safety
    /// Run on this same IMM's original hierarchy/main owner, retaining its complete
    /// allocation and the supplied Root/View/component/code leases through calls
    /// and failure release. Escaping messages retain their original H/source leases.
    pub unsafe fn on_post_window_gained_focus(&self, view: &ViewReference,
        attributes: &crate::native_window_manager_layout_params::WindowAttributesReference) -> Result<(), CallbackFailure> {
        let mut force_focus = false;
        {
            let _original_monitor = self.h_monitor.lock();
            self.on_view_focus_changed_internal(Some(view), true)?;
            let same = same_view(self.fields.lock().unwrap_or_else(|e| e.into_inner()).served_view.as_ref(), Some(view));
            if same && !self.has_active_input_connection_internal(view)? { force_focus = true; }
        }
        let soft_mode = attributes.attributes().soft_input_mode.load(Ordering::Relaxed);
        let window_flags = attributes.attributes().flags.load(Ordering::Relaxed);
        let start_flags = self.get_start_input_flags(view, 0)? | 8;
        crate::native_ime_tracing::get_instance()?.trigger_client_dump(Some(&
            "InputMethodManager.DelegateImpl#startInputAsyncOnWindowFocusGain".to_utf16_vec()), Some(self), None)?;
        let check = {
            let _original_monitor = self.h_monitor.lock();
            let root = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view.clone();
            let Some(root) = root else { return Ok(()); };
            {
                let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                if fields.restart_on_next_window_focus { fields.restart_on_next_window_focus = false; force_focus = true; }
            }
            self.check_focus_internal_locked(force_focus, root.as_ref())?
        };
        if check && self.start_input_on_window_focus_gain_internal(1, Some(view), start_flags, soft_mode, window_flags)? { return Ok(()); }
        let _original_monitor = self.h_monitor.lock();
        native_trace_client::trace_begin(1 << 5, Some("IMM.startInputOrWindowGainedFocus"));
        let client = InputMethodManager::client_binder(&self.same.upgrade().expect("active same IMM source"))?;
        let window = view.view().get_window_token()?;
        let root = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let target_sdk = root.application_target_sdk()?;
        let _ignored = global_invoker::start_input_or_window_gained_focus(StartInputRequest { reason: 2,
            client: Some(client), window, start_input_flags: start_flags, soft_input_mode: soft_mode, window_flags,
            editor: None, input_connection: None, accessibility_connection: None,
            unverified_target_sdk: target_sdk, user_id: native_process_uid::my_uid() / 100000,
            ime_dispatcher: Some(self.ime_dispatcher.clone()) })?;
        native_trace_client::trace_end(1 << 5); // Original normal-only tail, not finally.
        Ok(())
    }
    /// # Safety
    /// Run on this same IMM's original hierarchy/main owner, retaining its complete
    /// allocation and the supplied Root/View/component/code leases through calls
    /// and failure release. Escaping messages retain their original H/source leases.
    pub unsafe fn on_window_lost_focus(&self, root: &Arc<dyn InputMethodRoot>) -> Result<(), CallbackFailure> {
        let _original_monitor = self.h_monitor.lock();
        let current = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view.clone();
        if same_root(current.as_deref(), Some(&root.root_reference())) {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view_window_focused = false;
            self.clear_cur_root_view_if_needed()?;
        }
        Ok(())
    }
    /// # Safety
    /// Run on this same IMM's original hierarchy/main owner, retaining its complete
    /// allocation and the supplied Root/View/component/code leases through calls
    /// and failure release. Escaping messages retain their original H/source leases.
    pub unsafe fn on_view_focus_changed(&self, view: Option<&ViewReference>, focus: bool) -> Result<(), CallbackFailure> {
        self.on_view_focus_changed_internal(view, focus)
    }
    unsafe fn on_view_focus_changed_internal(&self, view: Option<&ViewReference>, focus: bool) -> Result<(), CallbackFailure> {
        let Some(view) = view else { return Ok(()); };
        if view.view().is_temporarily_detached() { return Ok(()); }
        let root = view.view().get_view_root_impl()?;
        {
            let _original_monitor = self.h_monitor.lock();
            let current = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view.clone();
            if !same_root(current.as_deref(), root.as_ref()) { return Ok(()); }
            if !view.view().has_ime_focus()? || !view.view().has_window_focus()? { return Ok(()); }
            if focus {
                let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).next_served_view.replace(view.clone());
                drop(retired);
            }
        }
        root.ok_or_else(native_throwable_sdk::null_pointer_failure)?.dispatch_check_focus()
    }
    /// # Safety
    /// Run on this same IMM's original hierarchy/main owner, retaining its complete
    /// allocation and the supplied Root/View/component/code leases through calls
    /// and failure release. Escaping messages retain their original H/source leases.
    pub unsafe fn on_scheduled_check_focus(&self, root: &Arc<dyn InputMethodRoot>) -> Result<(), CallbackFailure> {
        {
            let _original_monitor = self.h_monitor.lock();
            if !self.check_focus_internal_locked(false, root.as_ref())? { return Ok(()); }
        }
        self.start_input_on_window_focus_gain_internal(3, None, 0, 0, 0).map(|_| ())
    }
    /// # Safety
    /// Run on this same IMM's original hierarchy/main owner, retaining its complete
    /// allocation and the supplied Root/View/component/code leases through calls
    /// and failure release. Escaping messages retain their original H/source leases.
    pub unsafe fn on_view_detached_from_window(&self, view: &ViewReference,
        root: &Arc<dyn InputMethodRoot>) -> Result<(), CallbackFailure> {
        let _original_monitor = self.h_monitor.lock();
        let current = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view.clone();
        if !same_root(current.as_deref(), view.view().get_view_root_impl()?.as_ref()) { return Ok(()); }
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if same_view(fields.next_served_view.as_ref(), Some(view)) { fields.next_served_view.take() } else { None }
        };
        drop(retired);
        if same_view(self.fields.lock().unwrap_or_else(|e| e.into_inner()).served_view.as_ref(), Some(view)) {
            root.root_reference().dispatch_check_focus()?;
        }
        Ok(())
    }
    /// # Safety
    /// Run on this same IMM's original hierarchy/main owner, retaining its complete
    /// allocation and the supplied Root/View/component/code leases through calls
    /// and failure release. Escaping messages retain their original H/source leases.
    pub unsafe fn on_window_dismissed(&self, root: &Arc<dyn InputMethodRoot>) -> Result<(), CallbackFailure> {
        let _original_monitor = self.h_monitor.lock();
        let current = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view.clone();
        if !same_root(current.as_deref(), Some(&root.root_reference())) { return Ok(()); }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).served_view.is_some() { self.finish_input_locked()?; }
        self.set_current_root_view_locked(None)
    }
    unsafe fn clear_cur_root_view_if_needed(&self) -> Result<bool, CallbackFailure> {
        let clear = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            !fields.active && !fields.cur_root_view_window_focused
        };
        if clear { self.finish_input_locked()?; self.set_current_root_view_locked(None)?; }
        Ok(clear)
    }
    unsafe fn finish_input_locked(&self) -> Result<(), CallbackFailure> {
        let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).virtual_display_to_screen_matrix.take(); drop(retired);
        let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).next_served_view.take(); drop(retired);
        let cleared = self.fields.lock().unwrap_or_else(|e| e.into_inner()).served_view.take();
        if cleared.is_some() {
            let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).completions.take(); drop(retired);
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).served_connecting = false;
            self.clear_connection_locked()?;
        }
        self.ime_dispatcher.clear()?;
        drop(cleared);
        Ok(())
    }

    pub(in crate::native_input_method_manager) unsafe fn handle_set_interactive(self: &Arc<Self>, interactive: bool, fullscreen: bool)
        -> Result<(), CallbackFailure> {
        let _monitor = self.h_monitor.lock();
        let current = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.active = interactive;
            fields.fullscreen_mode = fullscreen;
            fields.cur_root_view.clone()
        };
        if interactive {
            let Some(root) = current else { return Ok(()); };
            let Some(view) = root.root_view()? else { return Ok(()); };
            let action = Arc::new_cyclic(|same| RestoreInteractiveFocus {
                same: same.clone(), owner: self.clone(), root, token: CallbackToken::new(),
            });
            view.post_queued_action(action, 0)?;
            return Ok(());
        }
        self.finish_input_locked()?;
        let (method, accessibility_sessions) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.cur_bind_state.as_ref().and_then(|state| state.method.clone()),
                fields.accessibility_sessions.clone())
        };
        if let Some(method) = method { method.finish_input()?; }
        if !accessibility_sessions.is_empty() {
            return Err(unpaired("IMM actual accessibility session finishInput"));
        }
        Ok(())
    }
    pub(super) unsafe fn clear_connection_locked(&self) -> Result<(), CallbackFailure> {
        let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).current_editor_info.take(); drop(retired);
        let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).previous_view_focus_parameters.take(); drop(retired);
        let connection = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .served_input_connection.clone();
        if let Some(connection) = connection {
            connection.deactivate()?;
            let retired = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.served_input_connection.take(), fields.served_input_connection_handler.take())
            };
            drop(retired);
        }
        Ok(())
    }

    unsafe fn close_current_input(&self) -> Result<(), CallbackFailure> {
        const ORIGIN_CLIENT_HIDE_SOFT_INPUT: i32 = 2;
        const REASON_HIDE_SOFT_INPUT: i32 = 4;
        const PHASE_CLIENT_VIEW_SERVED: i32 = 1;
        const HIDE_NOT_ALWAYS: i32 = 2;
        let logging = crate::native_ime_tracker::for_logging()?;
        let issued = logging.on_request_hide(None, native_process_uid::my_uid(),
            ORIGIN_CLIENT_HIDE_SOFT_INPUT, REASON_HIDE_SOFT_INPUT)?;
        let token = Some(issued.as_ref());
        let latency = crate::native_ime_tracker_metrics::for_latency()?;
        latency.on_request_hide(token, ORIGIN_CLIENT_HIDE_SOFT_INPUT, REASON_HIDE_SOFT_INPUT)?;

        let _monitor = self.h_monitor.lock();
        let current = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .cur_root_view.clone();
        let view = match current {
            Some(root) => root.root_view()?,
            None => None,
        };
        let Some(view) = view else {
            logging.on_failed(token, PHASE_CLIENT_VIEW_SERVED)?;
            latency.on_hide_failed(token, PHASE_CLIENT_VIEW_SERVED)?;
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "InputMethodManager",
                "No current root view, ignoring closeCurrentInput()");
            return Ok(());
        };
        logging.on_progress(token, PHASE_CLIENT_VIEW_SERVED)?;
        let client = Self::client_binder(&self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let window = view.view().get_window_token()?;
        global_invoker::hide_soft_input(Some(client), window, Some(&issued), HIDE_NOT_ALWAYS, None,
            REASON_HIDE_SOFT_INPUT).map(|_| ())
    }
    unsafe fn check_focus_internal_locked(&self, force: bool, root: &dyn InputMethodRoot) -> Result<bool, CallbackFailure> {
        let current = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view.clone();
        if !same_root(current.as_deref(), Some(&root.root_reference())) { return Ok(false); }
        let (served, next) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.served_view.clone(), fields.next_served_view.clone())
        };
        if same_view(served.as_ref(), next.as_ref()) && !force { return Ok(false); }
        if next.is_none() {
            self.finish_input_locked()?;
            self.close_current_input()?;
            return Ok(false);
        }
        let retired = std::mem::replace(&mut self.fields.lock().unwrap_or_else(|e| e.into_inner()).served_view, next); drop(retired);
        let connection = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .served_input_connection.clone();
        if let Some(connection) = connection {
            connection.finish_composing_text_from_imm()?;
        }
        Ok(true)
    }
    unsafe fn has_active_input_connection_internal(&self, view: &ViewReference) -> Result<bool, CallbackFailure> {
        let _original_monitor = self.h_monitor.lock();
        if !self.has_served_view_locked(Some(view))? {
            return Ok(false);
        }
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.cur_bind_state.as_ref().and_then(|state| state.method.as_ref()).is_none() {
            return Ok(false);
        }
        Ok(fields.served_input_connection.as_ref().is_some_and(|connection| connection.is_associated_with(view)))
    }
    fn get_start_input_flags(&self, view: &ViewReference, flags: i32) -> Result<i32, CallbackFailure> {
        Ok(flags | 1 | if view.allocation()?.on_check_is_text_editor()? { 2 } else { 0 })
    }
    // Original isActive/checkFocus entry; its editing/API caller is not yet paired.
    #[allow(dead_code)]
    unsafe fn check_focus(&self) -> Result<(), CallbackFailure> {
        {
            let _original_monitor = self.h_monitor.lock();
            let root = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view.clone();
            let Some(root) = root else { return Ok(()); };
            if !self.check_focus_internal_locked(false, root.as_ref())? { return Ok(()); }
        }
        self.start_input_on_window_focus_gain_internal(5, None, 0, 0, 0).map(|_| ())
    }
    unsafe fn start_input_on_window_focus_gain_internal(&self, reason: i32, view: Option<&ViewReference>,
        flags: i32, soft_mode: i32, window_flags: i32) -> Result<bool, CallbackFailure> {
        {
            let _original_monitor = self.h_monitor.lock();
            let old = self.fields.lock().unwrap_or_else(|e| e.into_inner()).current_editor_info.take(); drop(old);
            let old = self.fields.lock().unwrap_or_else(|e| e.into_inner()).completions.take(); drop(old);
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).served_connecting = true;
        }
        let window = match view { Some(view) => view.view().get_window_token()?, None => None };
        self.start_input_inner(reason, window, flags, soft_mode, window_flags)
    }
    pub(in crate::native_input_method_manager) unsafe fn handle_set_active(&self, active: bool, fullscreen: bool) -> Result<(), CallbackFailure> {
        {
            let _original_monitor = self.h_monitor.lock();
            {
                let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                fields.active = active;
                fields.fullscreen_mode = fullscreen;
            }
            if !active {
                self.fields.lock().unwrap_or_else(|e| e.into_inner()).restart_on_next_window_focus = true;
                self.fallback_input_connection.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .finish_composing_text_from_imm()?;
                if self.clear_cur_root_view_if_needed()? { return Ok(()); }
            }
            let view = {
                let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                if fields.cur_root_view.is_some() { fields.served_view.clone() } else { None }
            };
            let Some(view) = view else { return Ok(()); };
            // Original canStartInput first checks window focus, then the actual
            // Autofill UI query. Non-editor does not bypass this control flow.
            if !view.view().has_window_focus()? {
                return Err(unpaired("IMM canStartInput actual Autofill UI query"));
            }
            let root = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view.clone();
            let Some(root) = root else { return Ok(()); };
            let restart = self.fields.lock().unwrap_or_else(|e| e.into_inner()).restart_on_next_window_focus;
            if !self.check_focus_internal_locked(restart, root.as_ref())? { return Ok(()); }
            let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).current_editor_info.take(); drop(retired);
            let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).completions.take(); drop(retired);
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).served_connecting = true;
        }
        self.start_input_inner(if active { 8 } else { 9 }, None, 0, 0, 0).map(|_| ())
    }
    pub(super) unsafe fn start_input_inner(&self, reason: i32, mut window: Option<binder::SpIBinder>,
        mut flags: i32, mut soft_mode: i32, mut window_flags: i32) -> Result<bool, CallbackFailure> {
        let view = {
            let _original_monitor = self.h_monitor.lock();
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.cur_root_view.is_some() { fields.served_view.clone() } else { None }
        };
        let Some(view) = view else { return Ok(false); };
        let Some(handler) = view.view().handler()? else {
            self.close_current_input()?;
            return Ok(false);
        };
        if !handler.is_current_thread() {
            // The view is running on a different thread than our own, so reschedule
            // the work over there: vh.post(() -> startInputOnWindowFocusGainInternal(...)).
            // The served view is attached (it has a Handler), so View.post reaches vh.
            let owner = self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let action = Arc::new_cyclic(|same| RescheduledStartInput {
                same: same.clone(), owner, reason, token: CallbackToken::new(),
            });
            view.post_queued_action(action, 0)?;
            return Ok(false);
        }
        if window.is_none() {
            window = view.view().get_window_token()?;
            if window.is_none() {
                crate::native_log_output::error_record(crate::native_log_output::MAIN, "InputMethodManager", "ABORT input: ServedView must be attached to a Window");
                return Ok(false);
            }
            flags = self.get_start_input_flags(&view, flags)?;
            let root = view.view().get_view_root_impl()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            soft_mode = root.window_attributes().attributes().soft_input_mode.load(Ordering::Relaxed);
            window_flags = root.window_attributes().attributes().flags.load(Ordering::Relaxed);
        }
        let editor = crate::native_editor_info::EditorInfo::new();
        let context = view.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package = context.op_package_name()?;
        editor.fields.lock().unwrap_or_else(|e| e.into_inner()).package_name = package;
        let autofill_id = view.view().get_autofill_id()?;
        editor.fields.lock().unwrap_or_else(|e| e.into_inner()).autofill_id = Some(autofill_id);
        editor.fields.lock().unwrap_or_else(|e| e.into_inner()).field_id = view.view().id();
        let connection = view.allocation()?.on_create_input_connection(&editor)?;
        if connection.is_none() {
            editor.fields.lock().unwrap_or_else(|e| e.into_inner()).autofill_id = Some(crate::native_autofill_id::no_autofill_id());
            editor.fields.lock().unwrap_or_else(|e| e.into_inner()).field_id = 0;
        }
        let original_monitor = self.h_monitor.lock();
        let (served, connecting) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (if fields.cur_root_view.is_some() { fields.served_view.clone() } else { None }, fields.served_connecting)
        };
        if !same_view(served.as_ref(), Some(&view)) || !connecting {
            if reason == 6 {
                let established = {
                    let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                    fields.served_input_connection.clone().zip(fields.current_editor_info.clone())
                };
                if let Some((connection, info)) = established {
                    if let Some(connection) = connection.input_connection() {
                        self.report_input_connection_opened(&view, &connection, &info)?;
                    }
                }
            }
            return Ok(false);
        }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).current_editor_info.is_none() { flags |= 4; }
        let root = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_root_view.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        editor.fields.lock().unwrap_or_else(|e| e.into_inner()).initial_tool_type = root.last_click_tool_type();
        let copied = editor.create_copy_internal()?;
        let old = self.fields.lock().unwrap_or_else(|e| e.into_inner()).current_editor_info.replace(copied); drop(old);
        let previous = self.fields.lock().unwrap_or_else(|e| e.into_inner()).served_input_connection.clone();
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).served_connecting = false;
        if let Some(previous) = previous.as_ref() { previous.deactivate()?; }
        let manager = self.same.upgrade().expect("same live IMM consumer");
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.served_input_connection.take(), fields.served_input_connection_handler.take())
        };
        drop(retired);
        let remote = if let Some(connection) = &connection {
            let selection = {
                let fields = editor.fields.lock().unwrap_or_else(|e| e.into_inner());
                [fields.initial_sel_start, fields.initial_sel_end]
            };
            let retired = {
                let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                fields.cursor_selection = selection;
                fields.initial_selection = selection;
                fields.cursor_candidates = [-1; 2];
                fields.cursor_rect = crate::native_rect::Rect::default();
                fields.cursor_anchor_info.take()
            };
            drop(retired);
            // The ListView wrapper can initialize its own editor while resolving getHandler.
            let connection_handler = connection.handler()?;
            let queue = connection_handler.as_ref().unwrap_or(&handler).queue();
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).served_input_connection_handler = connection_handler;
            Some(RemoteInputConnection::new(Some(queue), connection.clone(), &manager,
                Some(Arc::downgrade(view.view())))?)
        } else { None };
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).served_input_connection = remote.clone();
        let can_skip = *OPTIMIZE_NONEDITABLE_VIEWS.get().expect("IMM class initialized")
            && previous.is_none() && connection.is_none()
            && self.is_switching_between_equivalent_noneditable_views(flags, reason, soft_mode, window_flags)?;
        let copied = self.fields.lock().unwrap_or_else(|e| e.into_inner()).current_editor_info.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let old = self.fields.lock().unwrap_or_else(|e| e.into_inner()).previous_view_focus_parameters.replace(
            ViewFocusParameters { editor: Some(copied), flags, reason, soft_mode, window_flags }); drop(old);
        if can_skip { return Ok(false); }
        let user = editor.fields.lock().unwrap_or_else(|e| e.into_inner()).target_input_method_user
            .unwrap_or_else(|| native_process_uid::my_uid() / 100000);
        native_trace_client::trace_begin(1 << 5, Some("IMM.startInputOrWindowGainedFocus"));
        let client = manager.client_binder()?;
        let input_connection = remote.as_ref().map(|connection| connection.binder_for_owner(&manager)).transpose()?;
        let target = view.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?.application_target_sdk()?;
        let result = global_invoker::start_input_or_window_gained_focus(StartInputRequest { reason, client: Some(client), window,
            start_input_flags: flags, soft_input_mode: soft_mode, window_flags, editor: Some(editor.clone()),
            input_connection, accessibility_connection: None, unverified_target_sdk: target,
            user_id: user, ime_dispatcher: Some(self.ime_dispatcher.clone()) })?;
        native_trace_client::trace_end(1 << 5);
        let Some(result) = result else {
            return Err(unpaired("IMM original Log.wtf unexpected null startInput reply"));
        };
        if result.matrix_values().is_some() { return Err(unpaired("IMM actual received display Matrix constructor")); }
        let old = self.fields.lock().unwrap_or_else(|e| e.into_inner()).virtual_display_to_screen_matrix.take(); drop(old);
        if result.id.is_some() {
            self.update_input_channel_locked(result.channel.clone())?;
            let state = crate::native_input_method_manager::binding_state::BindState::from_result(&result)?;
            let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_bind_state.replace(state);
            drop(retired);
            let retired = std::mem::take(&mut self.fields.lock().unwrap_or_else(|e| e.into_inner()).accessibility_sessions);
            drop(retired);
            if let Some(sessions) = &result.accessibility_sessions {
                for (id, session) in sessions {
                    if let Some(invoker) = crate::native_input_method_manager::binding_state::AccessibilitySessionInvoker::create_or_null(session.clone())? {
                        self.fields.lock().unwrap_or_else(|e| e.into_inner()).accessibility_sessions.push((*id, invoker));
                    }
                }
            }
        } else if let Some(channel) = &result.channel {
            let current = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_channel.clone();
            if !current.as_ref().map_or(false, |current| Arc::ptr_eq(current, channel)) { channel.dispose(); }
        }
        if result.result == 12 {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).restart_on_next_window_focus = true;
            let old = self.fields.lock().unwrap_or_else(|e| e.into_inner()).served_view.take(); drop(old);
        }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).completions.is_some() {
            return Err(unpaired("IMM actual completions session delivery"));
        }
        let has_served_view = self.fields.lock().unwrap_or_else(|e| e.into_inner()).served_view.is_some();
        drop(original_monitor);
        if result.method.is_some() && has_served_view {
            if let Some(connection) = connection {
                self.report_input_connection_opened(&view, &connection, &editor)?;
            }
        }
        Ok(true)
    }

    unsafe fn report_input_connection_opened(&self, view: &ViewReference,
        connection: &Arc<dyn crate::native_input_binding::InputConnection>,
        editor: &Arc<crate::native_editor_info::EditorInfo>) -> Result<(), CallbackFailure> {
        view.allocation()?.on_input_connection_opened(connection, editor)?;
        if let Some(root) = view.view().get_view_root_impl()? {
            root.input_connection_created(&view.as_reference())?;
        }
        Ok(())
    }
    // Called only under the original mH monitor. Field loans end before EditorInfo
    // equality/typed errors; the previous parameter object's roots remain alive.
    fn is_switching_between_equivalent_noneditable_views(&self, flags: i32, reason: i32,
        soft_mode: i32, window_flags: i32) -> Result<bool, CallbackFailure> {
        if flags & 8 != 0 || flags & 2 != 0 { return Ok(false); }
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .previous_view_focus_parameters.clone();
        let Some(previous) = previous else { return Ok(false); };
        let current = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .current_editor_info.clone();
        previous.same_as(current.as_ref(), flags, reason, soft_mode, window_flags)
    }

    // Preserve the original entry for its real caller, rather than invent one
    // in the current Home focus constructor or deleting its state machine.
    #[allow(dead_code)]
    pub(in crate::native_input_method_manager) fn is_active(&self) -> Result<bool, CallbackFailure> {
        unsafe { self.check_focus()?; }
        let _monitor = self.h_monitor.lock();
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(fields.cur_root_view.is_some() && fields.served_view.is_some()
            && fields.current_editor_info.is_some())
    }
}
impl crate::native_ime_tracing::ClientDump for InputMethodManager {
    fn dump_debug(&self, _: &mut crate::native_proto_output::Output, _: Option<&[u8]>) -> Result<(), CallbackFailure> {
        Err(unpaired("IMM enabled tracing actual dumpDebug"))
    }
}
impl RemoteInputConnection {
    // The real positive editing receiver, not construction, reaches this gate.
    #[allow(dead_code)]
    pub(in crate::native_input_method_manager) fn is_active(&self) -> Result<bool, CallbackFailure> {
        let parent = self.parent_input_method_manager.upgrade()
            .expect("incoming/queued original connection roots its parent IMM");
        Ok(parent.is_active()? && !self.is_finished())
    }
}
