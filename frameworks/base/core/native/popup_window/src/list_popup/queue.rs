// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ListPopupWindow.java
//   Copyright (C) 2010 The Android Open Source Project

//! Original ListPopupWindow Runnables on the Context's main Handler.
use super::{ListPopupWindow, Result, INPUT_METHOD_NOT_NEEDED};
use crate::{
    native_adapter::list_view::{ScrollListener, TOUCH_SCROLL},
    native_handler_runtime_owner::{self, Handler, Looper, uptime_millis},
    native_message::{obtain_with_callback, RustMessageCallback},
    native_view::{ViewObject, ViewReference},
};
use native_handler_runtime::{CallbackFailure, CallbackToken};
use native_utf16::EncodeUtf16 as _;
use std::sync::{Arc, Weak};

const EXPAND_LIST_TIMEOUT: u64 = 250;

enum Action {
    Show,
    HideSelector,
    Resize,
}

pub(super) struct PopupActions {
    /// Handler / owned / enqueue work on the Context main Looper / popup drop.
    handler: Handler,
    /// Selection hider / shared with Handler messages / reset a nonmodal list's selection / popup drop.
    hide: Arc<PopupAction>,
    /// Resize task / shared with Handler messages / refit rows around the IME / popup drop.
    resize: Arc<PopupAction>,
}

impl PopupActions {
    pub(super) fn handler() -> Result<Handler> {
        Handler::new_on_queue(Looper::main_queue().as_ref()).map_err(|failure| unsafe {
            CallbackFailure::from_owned_handle(failure.into_owned_runtime_handle())
        })
    }

    pub(super) fn new(handler: Handler, popup: Weak<ListPopupWindow>) -> Self {
        Self {
            handler,
            hide: PopupAction::new(Action::HideSelector, popup.clone()),
            resize: PopupAction::new(Action::Resize, popup),
        }
    }

    fn post(&self, action: Option<Arc<PopupAction>>, delay: u64) -> Result<()> {
        let callback = action.map(|action| action as Arc<dyn RustMessageCallback>);
        let message = obtain_with_callback(callback);
        message.send_at_time(&self.handler, uptime_millis().wrapping_add(delay)).map(|_| ())
    }

    pub(super) fn hide_selector(&self) -> Result<()> {
        self.post(Some(self.hide.clone()), 0)
    }

    fn resize_later(&self) -> Result<()> {
        self.post(Some(self.resize.clone()), EXPAND_LIST_TIMEOUT)
    }

    pub(super) fn cancel_resize(&self) {
        self.cancel(&self.resize);
    }

    pub(super) fn cancel(&self, action: &PopupAction) {
        // Message.callback stores this exact identity issued by the same shared queue.
        let token = unsafe {
            native_handler_runtime_owner::CallbackToken::from_raw(action.token.as_raw())
        };
        self.handler.remove_callbacks(token, None);
    }
}

impl Drop for PopupActions {
    fn drop(&mut self) {
        let _ = self.handler.remove_callbacks_and_messages(None);
    }
}

pub(super) struct PopupAction {
    /// ListPopupWindow / weak / apply the queued operation to the live popup / popup drop.
    popup: Weak<ListPopupWindow>,
    token: CallbackToken,
    kind: Action,
}

impl PopupAction {
    fn new(kind: Action, popup: Weak<ListPopupWindow>) -> Arc<Self> {
        Arc::new(Self { popup, token: CallbackToken::new(), kind })
    }

    pub(super) fn show(popup: Weak<ListPopupWindow>) -> Arc<Self> {
        Self::new(Action::Show, popup)
    }
}

impl RustMessageCallback for PopupAction {
    fn identity(&self) -> CallbackToken {
        self.token
    }

    fn class_name_utf16(&self) -> Option<Vec<u16>> {
        let name = match self.kind {
            Action::Show => "android.widget.ListPopupWindow$1",
            Action::HideSelector => "android.widget.ListPopupWindow$ListSelectorHider",
            Action::Resize => "android.widget.ListPopupWindow$ResizePopupRunnable",
        };
        Some(name.to_utf16_vec())
    }

    unsafe fn run(&self) -> Result<()> {
        let Some(popup) = self.popup.upgrade() else {
            return Ok(());
        };
        match self.kind {
            Action::Show => {
                if popup.anchor_has_window_token() {
                    unsafe { popup.show()? };
                }
                Ok(())
            }
            Action::HideSelector => popup.clear_list_selection(),
            Action::Resize => unsafe { popup.resize_list() },
        }
    }
}

impl ListPopupWindow {
    pub(super) fn post_show(&self) -> Result<()> {
        // The first content build creates the runnable. A normal dismissal
        // leaves it available to reopen the popup with the current anchor.
        let show = self.fields().show_action.clone();
        self.handler.post(show, 0)
    }

    unsafe fn resize_list(&self) -> Result<()> {
        let Some(list) = self.list() else {
            return Ok(());
        };
        if !list.inherited_view().is_attached_to_window() {
            return Ok(());
        }
        let (total, children) = list.dropdown_row_counts();
        if total > children && children <= self.fields().expand_maximum {
            self.popup.check_owner()?;
            self.popup.state().options.input_method_mode = INPUT_METHOD_NOT_NEEDED;
            unsafe { self.show()? };
        }
        Ok(())
    }
}

pub(super) struct PopupTouchInterceptor(pub(super) Weak<ListPopupWindow>);

impl crate::native_view::OnTouchListener for PopupTouchInterceptor {
    unsafe fn on_touch(
        &self,
        _view: &ViewReference,
        event: &crate::native_motion_event::MotionEvent,
    ) -> Result<bool> {
        if let Some(popup) = self.0.upgrade() {
            match event.action() {
                0 if popup.popup.is_showing() => {
                    let [width, height] = popup.popup.state().options.dimensions;
                    let point = event.point(0)?;
                    let (x, y) = (point.x as i32, point.y as i32);
                    if x >= 0 && x < width && y >= 0 && y < height {
                        popup.handler.resize_later()?;
                    }
                }
                1 => popup.handler.cancel_resize(),
                _ => {}
            }
        }
        Ok(false)
    }
}

pub(super) struct PopupScroll(pub(super) Weak<ListPopupWindow>);

impl ScrollListener for PopupScroll {
    fn scroll(&self, _list: &ViewReference, _first: i32, _visible: i32, _total: i32) -> Result<()> {
        Ok(())
    }

    fn state_changed(&self, _list: &ViewReference, state: i32) -> Result<()> {
        if state == TOUCH_SCROLL {
            if let Some(popup) = self.0.upgrade() {
                let should_resize = {
                    let fields = popup.popup.state();
                    fields.options.input_method_mode != INPUT_METHOD_NOT_NEEDED
                        && fields.content.is_some()
                };
                if should_resize {
                    popup.handler.cancel_resize();
                    unsafe { popup.resize_list()? };
                }
            }
        }
        Ok(())
    }
}
