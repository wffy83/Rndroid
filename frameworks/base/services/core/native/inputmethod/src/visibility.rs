// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ImeVisibilityStateComputer's actual constructor and WMS target listener.
use crate::input_method::{boundary, service::InputMethodManagerService};
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime;
use native_handler_runtime::CallbackFailure;
use crate::window_manager::window_manager_local_service::{ImeTargetChangeListener, WindowManagerInternal,
    WindowManagerInternalBinding};
use std::sync::{Arc, Mutex, Weak};

// Preserve original constructor state/roots; subsequent nonempty consumers remain unpaired.
#[allow(dead_code)]
pub(super) struct WindowState {
    soft_input_mode: i32, window_flags: i32, ime_display_id: i32,
    ime_focus_changed: bool, editor_focused: bool, start_input_by_gain_focus: bool,
    requested_ime_visible: bool, request_ime_token: Option<binder::SpIBinder>,
}
#[derive(Default)]
struct Policy {
    // Original display policy state, not queried by the selected startup path.
    #[allow(dead_code)]
    hidden_by_display: bool,
    a11y_no_keyboard: bool,
    pending_a11y_hide: bool,
}
#[derive(Default)]
struct Fields {
    request_windows: Vec<(Option<binder::WpIBinder>, Arc<Mutex<WindowState>>)>,
    // Original show/screenshot state; nonempty UI consumers remain unpaired.
    #[allow(dead_code)]
    requested_explicitly: bool,
    #[allow(dead_code)]
    show_forced: bool,
    #[allow(dead_code)]
    input_shown: bool,
    requested_screenshot: bool,
    policy: Policy,
    visible_overlay: Option<binder::SpIBinder>, visible_input_target: Option<binder::SpIBinder>,
}
impl Fields {
    fn expunge_windows(&mut self)
        -> (Vec<(Option<binder::WpIBinder>, Arc<Mutex<WindowState>>)>, Vec<binder::SpIBinder>) {
        let mut retired = Vec::new();
        let mut rooted = Vec::new();
        let mut index = 0;
        while index < self.request_windows.len() {
            match self.request_windows[index].0.as_ref() {
                // WeakHashMap's real null key is not a collected weak key.
                None => index += 1,
                Some(key) => match key.promote() {
                    None => retired.push(self.request_windows.remove(index)),
                    Some(binder) => { rooted.push(binder); index += 1; },
                },
            }
        }
        (retired, rooted)
    }
}
pub(super) struct ImeVisibilityStateComputer {
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    service: Weak<InputMethodManagerService>,
    window_manager: Option<WindowManagerInternalBinding>,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    display_validator: WindowManagerInternalBinding,
    fields: Mutex<Fields>,
}
pub(super) struct VisibilityResult { pub(super) state: i32, pub(super) reason: i32 }
pub(super) enum InteractiveVisibility { ShowSnapshot, RemoveSnapshot }
struct TargetListener {
    computer: Arc<ImeVisibilityStateComputer>,
    // WMS and each in-progress callback retain the real service until foreign return;
    // its stored WMI/policy members are inward bindings, not a strong return ring.
    service: Arc<InputMethodManagerService>,
}
impl ImeTargetChangeListener for TargetListener {
    fn on_ime_target_overlay_visibility_changed(&self, token: Option<&binder::SpIBinder>,
        window_type: i32, visible: bool, removed: bool) -> Result<(), CallbackFailure> {
        let replacement = if visible && !removed && window_type != 3 { token.cloned() } else { None };
        let old = {
            let mut fields = self.computer.fields.lock().unwrap_or_else(|error| error.into_inner());
            std::mem::replace(&mut fields.visible_overlay, replacement)
        };
        drop(old);
        Ok(())
    }
    fn on_ime_input_target_visibility_changed(&self, token: Option<&binder::SpIBinder>,
        visible: bool, removed: bool) -> Result<(), CallbackFailure> {
        let hide = {
            let fields = self.computer.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.visible_input_target.as_ref() == token && (!visible || removed)
                && fields.visible_overlay.is_some()
        };
        if hide { self.service.on_apply_ime_visibility_from_computer(token)?; }
        // The original write is after the synchronous hide; failures do not roll it forward.
        let old = {
            let mut fields = self.computer.fields.lock().unwrap_or_else(|error| error.into_inner());
            std::mem::replace(&mut fields.visible_input_target,
                if visible && !removed { token.cloned() } else { None })
        };
        drop(old);
        Ok(())
    }
}
impl ImeVisibilityStateComputer {
    pub(super) fn set_a11y_request_no_soft_keyboard(&self, mode: i32) -> bool {
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        fields.policy.a11y_no_keyboard = (mode & 3) == 1;
        if fields.policy.a11y_no_keyboard { fields.policy.pending_a11y_hide = true; }
        fields.policy.a11y_no_keyboard
    }
    pub(super) fn current_window_show_requested(&self) -> Result<bool, CallbackFailure> {
        let service = self.service.upgrade().expect("caller roots actual IMMS");
        let current = service.current_focused_window.lock().unwrap_or_else(|e| e.into_inner()).clone();
        Ok(self.window_state(current.as_ref()).map_or(false, |state|
            state.lock().unwrap_or_else(|e| e.into_inner()).requested_ime_visible))
    }
    pub(super) fn show_forced(&self) -> bool {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).show_forced
    }
    pub(super) fn clear_show_forced(&self) {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).show_forced = false;
    }
    pub(super) fn window_state(&self, token: Option<&binder::SpIBinder>) -> Option<Arc<Mutex<WindowState>>> {
        let key = token.map(|token| token.clone().downgrade());
        let (state, retired) = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            let retired = fields.expunge_windows();
            let state = fields.request_windows.iter()
                .find(|(entry_key, _)| entry_key == &key).map(|(_, state)| state.clone());
            (state, retired)
        };
        drop(retired);
        state
    }

    pub(super) fn window_for_request(&self, token: Option<&binder::SpIBinder>) -> Option<binder::SpIBinder> {
        let (window, retired) = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            let retired = fields.expunge_windows();
            let window = fields.request_windows.iter().find_map(|(key, state)| {
                let state = state.lock().unwrap_or_else(|e| e.into_inner());
                if state.request_ime_token.as_ref() != token { return None; }
                Some(key.as_ref().and_then(binder::WpIBinder::promote))
            });
            (window, retired)
        };
        drop(retired);
        window.unwrap_or_else(|| {
            let service = self.service.upgrade().expect("caller roots actual IMMS");
            let focused = service.current_focused_window.lock().unwrap_or_else(|e| e.into_inner()).clone();
            focused
        })
    }

    pub(super) fn on_interactive_changed(&self, token: Option<&binder::SpIBinder>, interactive: bool)
        -> Option<InteractiveVisibility> {
        let requested_visible = self.window_state(token).map_or(false, |state|
            state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).requested_ime_visible);
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if requested_visible && fields.input_shown && !interactive {
            fields.requested_screenshot = true;
            return Some(InteractiveVisibility::ShowSnapshot);
        }
        if interactive && fields.requested_screenshot {
            fields.requested_screenshot = false;
            return Some(InteractiveVisibility::RemoveSnapshot);
        }
        None
    }
    fn put_window_state(&self, token: Option<&binder::SpIBinder>, state: Arc<Mutex<WindowState>>) {
        let key = token.map(|token| token.clone().downgrade());
        let (previous, retired) = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            let retired = fields.expunge_windows();
            let index = fields.request_windows.iter().position(|(entry_key, _)| entry_key == &key);
            let previous = match index {
                Some(index) => Some(std::mem::replace(&mut fields.request_windows[index].1, state)),
                None => { fields.request_windows.push((key, state)); None },
            };
            (previous, retired)
        };
        drop(previous);
        drop(retired);
    }
    pub(super) fn set_window_state(&self, token: &binder::SpIBinder, soft_input_mode: i32,
        window_flags: i32, ime_focus_changed: bool, editor_focused: bool, start_input_by_gain_focus: bool)
        -> Arc<Mutex<WindowState>> {
        let state = Arc::new(Mutex::new(WindowState { soft_input_mode, window_flags,
            ime_display_id: 0, ime_focus_changed, editor_focused, start_input_by_gain_focus,
            requested_ime_visible: false, request_ime_token: None }));
        if let Some(previous) = self.window_state(Some(token)) {
            if editor_focused {
                let requested = previous.lock().unwrap_or_else(|e| e.into_inner()).requested_ime_visible;
                state.lock().unwrap_or_else(|e| e.into_inner()).requested_ime_visible = requested;
            }
        }
        self.put_window_state(Some(token), state.clone());
        state
    }
    pub(super) fn compute_ime_display_id(&self, state: &Arc<Mutex<WindowState>>, display: i32)
        -> Result<i32, CallbackFailure> {
        let shown = if display == 0 || display == -1 { 0 } else {
            match self.display_ime_policy(display)? { 0 => display, 2 => -1, _ => 0 }
        };
        state.lock().unwrap_or_else(|e| e.into_inner()).ime_display_id = shown;
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).policy.hidden_by_display = shown == -1;
        Ok(shown)
    }
    pub(super) fn hidden_by_display_policy(&self) -> bool {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).policy.hidden_by_display
    }
    pub(super) fn compute_state(&self, window: &binder::SpIBinder,
        state: &Arc<Mutex<WindowState>>, allow_visible: bool)
        -> Result<Option<VisibilityResult>, CallbackFailure> {
        let service = self.service.upgrade().expect("caller roots actual IMMS");
        let (mode, flags, focus_changed, editor, gain) = {
            let state = state.lock().unwrap_or_else(|e| e.into_inner());
            (state.soft_input_mode, state.window_flags, state.ime_focus_changed,
                state.editor_focused, state.start_input_by_gain_focus)
        };
        let auto_show = mode & 0xf0 == 0x10 ||
            crate::input_method::locale_matching::configuration(service.resources()?)?.screen_layout & 0xf >= 3;
        let forward = mode & 0x100 != 0;
        let result = |state, reason| Some(VisibilityResult { state, reason });
        let policy_allows_restore = match mode & 0xf {
            3 => false,
            2 => !forward,
            _ => true,
        };
        if editor && policy_allows_restore
            && self.window_manager.as_ref().and_then(WindowManagerInternalBinding::upgrade)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .should_restore_ime_visibility(Some(window))? {
            state.lock().unwrap_or_else(|e| e.into_inner()).requested_ime_visible = true;
            self.put_window_state(Some(window), state.clone());
            return Ok(result(7, 23));
        }
        match mode & 0xf {
            0 => {
                if focus_changed && (!editor || !auto_show) {
                    let input_flags = flags & (8 | 0x20000);
                    if input_flags == 0 || input_flags == (8 | 0x20000) { return Ok(result(6, 12)); }
                } else if editor && auto_show && forward { return Ok(result(7, 6)); }
            }
            1 => {
                let last = service.fields.lock().unwrap_or_else(|e| e.into_inner()).last_ime_target_window.clone();
                if let Some(previous) = self.window_state(last.as_ref()) {
                    let requested = previous.lock().unwrap_or_else(|e| e.into_inner()).requested_ime_visible;
                    state.lock().unwrap_or_else(|e| e.into_inner()).requested_ime_visible = requested;
                }
            }
            2 if forward => return Ok(result(5, 13)),
            3 if focus_changed => return Ok(result(5, 14)),
            4 if forward => {
                if allow_visible { return Ok(result(7, 7)); }
                native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                    "InputMethodManagerService", "SOFT_INPUT_STATE_VISIBLE is ignored because there is no focused view that also returns true from View#onCheckIsTextEditor()");
            }
            5 => {
                if allow_visible { if focus_changed { return Ok(result(7, 8)); } }
                else { native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                    "InputMethodManagerService", "SOFT_INPUT_STATE_ALWAYS_VISIBLE is ignored because there is no focused view that also returns true from View#onCheckIsTextEditor()"); }
            }
            _ => {},
        }
        if !focus_changed && gain { return Ok(result(5, 21)); }
        if !editor && self.fields.lock().unwrap_or_else(|e| e.into_inner()).input_shown && gain
            && service._device_configs.should_hide_ime_when_no_editor_focus() { return Ok(result(5, 33)); }
        Ok(None)
    }
    pub(super) fn record_show_request(&self, token: Option<&native_framework::native_ime_tracker_token::Token>,
        flags: i32) -> Result<bool, CallbackFailure> {
        let logger = native_framework::native_ime_tracker::for_logging()?;
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.policy.a11y_no_keyboard || fields.policy.hidden_by_display {
                drop(fields);
                logger.on_failed(token, 4)?;
                return Ok(false);
            }
            if flags & 2 != 0 {
                fields.show_forced = true;
                fields.requested_explicitly = true;
            } else if flags & 1 == 0 {
                fields.requested_explicitly = true;
            }
        }
        logger.on_progress(token, 4)?;
        Ok(true)
    }
    pub(super) fn ime_show_flags(&self) -> i32 {
        let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        if fields.show_forced { 3 } else if fields.requested_explicitly { 1 } else { 0 }
    }
    pub(super) fn can_hide_ime(&self, token: Option<&native_framework::native_ime_tracker_token::Token>, flags: i32)
        -> Result<bool, CallbackFailure> {
        let logger = native_framework::native_ime_tracker::for_logging()?;
        if flags & 1 != 0 {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.requested_explicitly || fields.show_forced {
                drop(fields); logger.on_failed(token, 6)?; return Ok(false);
            }
        }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).show_forced && flags & 2 != 0 {
            logger.on_failed(token, 7)?; return Ok(false);
        }
        logger.on_progress(token, 7)?;
        Ok(true)
    }
    pub(super) fn request_visibility(&self, token: Option<&binder::SpIBinder>, show: bool)
        -> Result<(), CallbackFailure> {
        let state = self.window_state(token).unwrap_or_else(|| Arc::new(Mutex::new(WindowState {
            soft_input_mode: 0, window_flags: 0, ime_display_id: 0, ime_focus_changed: false,
            editor_focused: false, start_input_by_gain_focus: false, requested_ime_visible: false,
            request_ime_token: None })));
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if !fields.policy.pending_a11y_hide {
                state.lock().unwrap_or_else(|e| e.into_inner()).requested_ime_visible = show;
            } else { fields.policy.pending_a11y_hide = false; }
        }
        let request = native_framework::native_framework_binder_client::new_binder_token()
            .map_err(|status| native_binder_failure_sdk::status_to_callback_failure(status.into()))?;
        let retired = state.lock().unwrap_or_else(|e| e.into_inner()).request_ime_token.replace(request); drop(retired);
        self.put_window_state(token, state);
        Ok(())
    }
    pub(super) fn input_shown(&self) -> bool {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).input_shown
    }
    pub(super) fn set_input_shown(&self, shown: bool) {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).input_shown = shown;
    }
    pub(super) fn clear_show_flags(&self) {
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.requested_explicitly = false; fields.show_forced = false; fields.input_shown = false;
    }
    pub(super) fn new(service: &Arc<InputMethodManagerService>) -> Result<Arc<Self>, CallbackFailure> {
        // Two independent LocalServices lookups, evaluated before the policy/constructor.
        let window_manager = WindowManagerInternal::get().map(WindowManagerInternal::into_binding);
        let validator = WindowManagerInternal::get()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?.into_binding();
        let policy = Policy::default();
        let computer = Arc::new(Self { service: Arc::downgrade(service), window_manager,
            display_validator: validator, fields: Mutex::new(Fields { policy, ..Fields::default() }) });
        let window_manager = computer.window_manager.as_ref()
            .and_then(WindowManagerInternalBinding::upgrade)
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        window_manager.set_input_method_target_change_listener(Some(Arc::new(TargetListener {
            computer: computer.clone(), service: service.clone(),
        })))?;
        Ok(computer)
    }
    // Original non-startup consumer is not selected by this registration/selection prefix.
    #[allow(dead_code)]
    pub(super) fn display_ime_policy(&self, display: i32) -> Result<i32, CallbackFailure> {
        self.display_validator.upgrade()
            .ok_or_else(|| boundary("original WMI display validator allocation was released"))?
            .get_display_ime_policy(display)
    }
}
