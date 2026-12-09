// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original search-bar controller. Its constructor/registration and empty
//! query path are part of cold AllApps; no search-result engine is fabricated.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::launcher::Launcher;
use super::apps_search_container_layout::AppsSearchContainerLayout;
use native_handler_runtime::{CallbackFailure, Handler};
use native_spannable_client::CharSequence;
use native_text_view_client::{EditorAction, EditorActionListener, TextView, TextWatchAction, TextWatcher};
use native_view_client::{OwnedView, View, ViewWeak};
use std::{cell::RefCell, rc::{Rc, Weak}, sync::Arc};

pub struct DefaultAppSearchAlgorithm {
    _app: Arc<crate::launcher_app_state::LauncherAppState>,
    result_handler: Handler,
    _add_no_results_message: bool,
}
impl DefaultAppSearchAlgorithm {
    pub fn new(activity: &Launcher, add_no_results_message: bool) -> Result<Rc<Self>, CallbackFailure> {
        let app = crate::launcher_app_state::LauncherAppState::get(activity.application_context())?;
        let executors = crate::image::class_fields()?.executors(activity.application_context())?;
        let result_handler = Handler::new_on_queue(Some(&executors.main.queue()))?;
        Ok(Rc::new(Self { _app: app, result_handler, _add_no_results_message: add_no_results_message }))
    }
    fn cancel(&self, interrupt: bool) -> Result<(), CallbackFailure> {
        if interrupt { self.result_handler.remove_callbacks_and_messages(None).map_err(CallbackFailure::new)?; }
        Ok(())
    }
}
struct State {
    callback: Option<ViewWeak<AppsSearchContainerLayout>>,
    launcher: Weak<Launcher>,
    input: Option<ViewWeak<AppsSearchContainerLayout>>,
    query: Option<native_spannable_client::TextString>,
    algorithm: Option<Rc<DefaultAppSearchAlgorithm>>,
}
pub struct AllAppsSearchBarController {
    state: RefCell<State>,
}
impl AllAppsSearchBarController {
    pub fn new() -> Self {
        Self { state: RefCell::new(State {
            callback: None, launcher: Weak::new(), input: None, query: None, algorithm: None,
        }) }
    }

    pub fn initialize(self: &Rc<Self>, algorithm: Rc<DefaultAppSearchAlgorithm>, input: ViewWeak<AppsSearchContainerLayout>,
        launcher: Weak<Launcher>, callback: ViewWeak<AppsSearchContainerLayout>) -> Result<(), CallbackFailure> {
        // Original assignments are separate: a failed listener registration
        // keeps mCallback/mLauncher/mInput, but not mSearchAlgorithm.
        let old = self.state.borrow_mut().callback.replace(callback); drop(old);
        self.state.borrow_mut().launcher = launcher;
        let old = self.state.borrow_mut().input.replace(input); drop(old);
        let original = self.input_result(None)?;
        let watcher = TextWatcher::new(self.clone());
        TextView::add_text_changed_listener(original.view(), Some(&watcher))?;
        let action = EditorActionListener::new(self.clone());
        let current = self.input_result(Some(&original))?;
        TextView::set_editor_action_listener(current.view(), Some(&action))?;
        let current = self.input_result(Some(&original))?;
        current.fields().extended()?.set_back_key_listener(Some(self.clone()))?;
        let current = self.input_result(Some(&original))?;
        current.fields().extended()?.change_focus_listener(self, true)?;
        let old = self.state.borrow_mut().algorithm.replace(algorithm); drop(old);
        Ok(())
    }

    /// Read mInput at each original expression after prior calls. Only an
    /// already completed same-target input can be reused; a callback's
    /// replacement gets its own original independent acceptance, and null
    /// remains the original NPE. No View/source is stored in controller state.
    fn input_result(&self, accepted: Option<&OwnedView<AppsSearchContainerLayout>>)
        -> Result<OwnedView<AppsSearchContainerLayout>, CallbackFailure> {
        let input = self.state.borrow().input.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(accepted) = accepted.filter(|accepted| input.identity() == accepted.result().member().identity()) {
            input.upgrade_in_source(accepted.view())
        } else {
            input.upgrade_on_owner()
        }
    }
    pub fn refresh_search_result(&self) -> Result<(), CallbackFailure> {
        let query = self.state.borrow().query.clone();
        if query.as_ref().map_or(true, |query| query.as_units().is_empty()) { return Ok(()); }
        let algorithm = self.state.borrow().algorithm.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        algorithm.cancel(false)?;
        // Same L1/L2 doSearch deferral as afterTextChanged.
        Ok(())
    }
    pub fn reset(self: &Rc<Self>) -> Result<(), CallbackFailure> {
        self.clear_search_result()?;
        let original = self.input_result(None)?;
        original.fields().extended()?.reset(original.view())?;
        let old = self.state.borrow_mut().query.take(); drop(old);
        // The actual set's remove compares this same original controller.
        let current = self.input_result(Some(&original))?;
        current.fields().extended()?.change_focus_listener(self, false)
    }
    /// Original OnBackKeyListener.onBackKey: only an empty trimmed query resets search.
    pub fn on_back_key(self: &Rc<Self>) -> Result<bool, CallbackFailure> {
        let input = self.input_result(None)?;
        let text = native_text_view_client::TextView::original_text(input.view(), false)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.to_string_value()?;
        if crate::utilities::Utilities::trim(Some(text.as_units()))?.is_empty() {
            self.reset()?;
            return Ok(true);
        }
        Ok(false)
    }
    fn clear_search_result(&self) -> Result<(), CallbackFailure> {
        let callback = self.state.borrow().callback.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // The typed read keeps this search view and its query builder on their owner.
        unsafe { callback.upgrade_on_owner()?.fields().clear_search_result() }
    }
    pub fn focus_changed(&self, focused: bool) -> Result<(), CallbackFailure> {
        if !focused {
            let launcher = self.state.borrow().launcher.upgrade().ok_or_else(|| crate::boundary("same AllApps search Launcher required"))?;
            if crate::config::feature_flags::FeatureFlags::enable_device_search(launcher.application_context())? { return Ok(()); }
            let input = self.state.borrow().input.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let input = input.upgrade_on_owner()?;
            input.fields().extended()?.hide_keyboard(input.view())?;
        }
        Ok(())
    }
}
impl TextWatchAction for AllAppsSearchBarController {
    fn on_text_changed(&self, text: &CharSequence, _start: i32, _before: i32, _count: i32)
        -> Result<(), CallbackFailure> {
        if text.has_builder_suggestion_spans()? {
            return Err(crate::boundary("positive AllApps composing text conversion is not selected at first construction"));
        }
        Ok(())
    }

    fn after_text_changed(&self, text: &CharSequence) -> Result<(), CallbackFailure> {
        let query = text.to_string_value()?;
        let empty = query.as_units().is_empty();
        let old = self.state.borrow_mut().query.replace(query);
        drop(old);
        let algorithm = self.state.borrow().algorithm.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        algorithm.cancel(empty)?;
        if empty {
            self.clear_search_result()?;
        }
        Ok(())
    }
}

impl EditorAction for AllAppsSearchBarController {
    fn on_editor_action(&self, _view: &View<'_>, action: i32,
        _event: Option<native_key_event_client::BorrowedKeyEvent<'_>>) -> Result<bool, CallbackFailure> {
        if action == 2 || action == 3 {
            return Err(crate::boundary("AllApps active highlighted search launch is not selected"));
        }
        Ok(false)
    }
}
