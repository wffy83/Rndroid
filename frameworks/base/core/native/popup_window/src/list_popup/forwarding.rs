// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ListPopupWindow.java
//   Copyright (C) 2010 The Android Open Source Project

//! ForwardingListener uses the source View's queue and the shown dropdown's touch owner.
use super::{super::anchor::weak_view, ListPopupWindow, Result};
use crate::{
    native_adapter::list_view::ListView,
    native_input_event::InputEvent,
    native_menu::PopupMenu,
    native_motion_event::MotionEvent,
    native_view::{
        AttachStateCallback, ConstructorResources, QueuedActionRoot, QueuedViewAction,
        ViewReference, ViewWeakBinding,
    },
    native_view_configuration::ViewConfiguration,
};
use native_handler_runtime::CallbackToken;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

struct TouchState {
    forwarding: bool,
    active_pointer: i32,
}

enum Target {
    List(Arc<ListPopupWindow>),
    Menu(Weak<PopupMenu>),
    ActionItem(Weak<dyn ActionItemPopup>),
}

/// Action buttons and their presenters already own the actual menu popup.
pub(crate) trait ActionItemPopup: Send + Sync {
    unsafe fn start(&self) -> Result<bool>;
    unsafe fn stop(&self) -> Result<bool>;
    fn list(&self) -> Option<Arc<ListView>>;
}

impl Target {
    unsafe fn start(&self) -> Result<bool> {
        match self {
            Self::List(popup) => {
                if !popup.popup.is_showing() {
                    unsafe { popup.show()? };
                }
            }
            Self::Menu(popup) => {
                let Some(popup) = popup.upgrade() else { return Ok(false); };
                unsafe { popup.show()? };
            }
            Self::ActionItem(popup) => return popup.upgrade().map_or(Ok(false), |popup| unsafe { popup.start() }),
        }
        Ok(true)
    }

    unsafe fn stop(&self) -> Result<bool> {
        match self {
            Self::List(popup) => {
                if popup.popup.is_showing() {
                    unsafe { popup.dismiss()? };
                }
                Ok(true)
            }
            Self::Menu(popup) => popup.upgrade().map_or(Ok(true), |popup| unsafe {
                popup.dismiss().map(|()| true)
            }),
            Self::ActionItem(popup) => popup.upgrade().map_or(Ok(true), |popup| unsafe { popup.stop() }),
        }
    }

    fn list(&self) -> Option<Arc<ListView>> {
        match self {
            Self::List(popup) => popup.shown_list(),
            Self::Menu(popup) => popup.upgrade().and_then(|popup| popup.menu_list()),
            Self::ActionItem(popup) => popup.upgrade().and_then(|popup| popup.list()),
        }
    }
}

pub(crate) struct ForwardingListener {
    same: Weak<Self>,
    source: ViewWeakBinding,
    target: Target,
    callbacks: OnceLock<ForwardingCallbacks>,
    attach: Arc<AttachStateCallback>,
    slop: f32,
    long_press_timeout: i64,
    state: Mutex<TouchState>,
}

struct ForwardingCallbacks {
    disallow_intercept: Arc<ForwardingAction>,
    trigger_long_press: Arc<ForwardingAction>,
}

impl ForwardingListener {
    pub(crate) unsafe fn new_action_item(target: Weak<dyn ActionItemPopup>, source: &ViewReference) -> Result<Arc<Self>> {
        unsafe { Self::for_target(Target::ActionItem(target), source) }
    }

    pub(super) unsafe fn new(popup: &ListPopupWindow, source: &ViewReference) -> Result<Arc<Self>> {
        let popup = popup.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { Self::for_target(Target::List(popup), source) }
    }

    /// # Safety
    /// The original menu and anchor are live on their UI owner.
    pub(crate) unsafe fn new_menu(
        menu: Weak<PopupMenu>,
        source: &ViewReference,
    ) -> Result<Arc<Self>> {
        unsafe { Self::for_target(Target::Menu(menu), source) }
    }

    unsafe fn for_target(target: Target, source: &ViewReference) -> Result<Arc<Self>> {
        unsafe { source.view().set_long_clickable(true)? };
        let context = source
            .view()
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = unsafe {
            ViewConfiguration::get(
                context.as_ref(),
                &ConstructorResources::framework().configuration,
            )?
        };
        let slop = configuration.scaled_touch_slop() as f32;
        let long_press_timeout = i64::from(
            (ViewConfiguration::tap_timeout() + ViewConfiguration::long_press_timeout()?) / 2,
        );
        let source_binding = weak_view(source)?;
        let callback = Arc::new_cyclic(|same: &Weak<Self>| {
            let weak = same.clone();
            Self {
                same: same.clone(),
                source: source_binding,
                target,
                slop,
                long_press_timeout,
                callbacks: OnceLock::new(),
                state: Mutex::new(TouchState {
                    forwarding: false,
                    active_pointer: -1,
                }),
                attach: Arc::new(move |source, attached| {
                    if !attached {
                        if let Some(callback) = weak.upgrade() {
                            *callback
                                .state
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner) = TouchState {
                                forwarding: false,
                                active_pointer: -1,
                            };
                            callback.clear_callbacks(source)?;
                        }
                    }
                    Ok(())
                }),
            }
        });
        source
            .view()
            .add_attach_state_callback(callback.attach.clone())?;
        Ok(callback)
    }

    fn source(&self) -> Result<Option<ViewReference>> {
        self.source
            .binding()
            .map(|binding| binding.rooted())
            .transpose()
    }

    pub(crate) unsafe fn on_touch(&self, event: &MotionEvent) -> Result<bool> {
        let Some(source) = self.source()? else {
            return Ok(false);
        };
        let was_forwarding = self
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .forwarding;
        let forwarding = if was_forwarding {
            let processed = unsafe { self.on_touch_forwarded(&source, event)? };
            processed || !unsafe { self.target.stop()? }
        } else if unsafe { self.observe_touch(&source, event)? && self.target.start()? } {
            unsafe { cancel_source_touch(&source)? };
            true
        } else {
            false
        };
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .forwarding = forwarding;
        Ok(forwarding || was_forwarding)
    }

    unsafe fn observe_touch(&self, source: &ViewReference, event: &MotionEvent) -> Result<bool> {
        if !source.view().is_enabled() {
            return Ok(false);
        }
        match event.action_masked() {
            0 => {
                self.state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .active_pointer = event.point(0)?.id;
                let callbacks = self.callbacks.get_or_init(|| ForwardingCallbacks {
                    disallow_intercept: ForwardingAction::new(self.same.clone(), Action::DisallowIntercept),
                    trigger_long_press: ForwardingAction::new(self.same.clone(), Action::LongPress),
                });
                unsafe {
                    source.post_queued_action(
                        callbacks.disallow_intercept.clone(),
                        i64::from(ViewConfiguration::tap_timeout()),
                    )?;
                    source.post_queued_action(
                        callbacks.trigger_long_press.clone(),
                        self.long_press_timeout,
                    )?;
                }
            }
            2 => {
                let active = self
                    .state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .active_pointer;
                let index = event.find_pointer_index(active);
                if index >= 0 {
                    let point = event.point(index)?;
                    if !source.view().point_in_view(point.x, point.y, self.slop) {
                        self.clear_callbacks(source)?;
                        unsafe { disallow_parent(source, true)? };
                        return Ok(true);
                    }
                }
            }
            1 | 3 => self.clear_callbacks(source)?,
            _ => {}
        }
        Ok(false)
    }

    fn clear_callbacks(&self, source: &ViewReference) -> Result<()> {
        if let Some(callbacks) = self.callbacks.get() {
            source.remove_queued_action(callbacks.trigger_long_press.as_ref())?;
            source.remove_queued_action(callbacks.disallow_intercept.as_ref())?;
        }
        Ok(())
    }

    unsafe fn on_long_press(&self, source: &ViewReference) -> Result<()> {
        self.clear_callbacks(source)?;
        if !source.view().is_enabled() || source.view().is_long_clickable() {
            return Ok(());
        }
        if !unsafe { self.target.start()? } {
            return Ok(());
        }
        unsafe {
            disallow_parent(source, true)?;
            cancel_source_touch(source)?;
        }
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .forwarding = true;
        Ok(())
    }

    unsafe fn on_touch_forwarded(
        &self,
        source: &ViewReference,
        event: &MotionEvent,
    ) -> Result<bool> {
        let Some(list) = self.target.list() else {
            return Ok(false);
        };
        use crate::native_view::ViewObject;
        let target = list.inherited_view();
        if !target.is_shown()? {
            return Ok(false);
        }
        let translated = event.obtain_no_history();
        let active = self
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .active_pointer;
        let handled = (|| unsafe {
            source.view().to_global_motion_event(&translated)?;
            target.to_local_motion_event(&translated)?;
            list.on_forwarded_dropdown_event(&translated, active)
        })();
        let recycled = translated.recycle();
        handled.and_then(|handled| {
            recycled.map(|()| handled && !matches!(event.action_masked(), 1 | 3))
        })
    }
}

impl crate::native_view::OnTouchListener for ForwardingListener {
    unsafe fn on_touch(&self, _source: &ViewReference, event: &MotionEvent) -> Result<bool> {
        unsafe { self.on_touch(event) }
    }
}

impl Drop for ForwardingListener {
    fn drop(&mut self) {
        if let Ok(Some(source)) = self.source() {
            let _ = self.clear_callbacks(&source);
            let _ = source.view().remove_attach_state_callback(&self.attach);
        }
    }
}

unsafe fn disallow_parent(source: &ViewReference, required: bool) -> Result<()> {
    if let Some(parent) = source.view().parent()? {
        unsafe { parent.request_disallow_intercept_touch_event(true)? };
    } else if required {
        return Err(native_throwable_sdk::null_pointer_failure());
    }
    Ok(())
}

unsafe fn cancel_source_touch(source: &ViewReference) -> Result<()> {
    let now = crate::native_system_clock_client::uptime_millis();
    let event = MotionEvent::obtain_single(now, now, 3, 0.0, 0.0, 0);
    let cancel = (|| unsafe { source.allocation()?.on_touch_event(&event).map(|_| ()) })();
    cancel.and(event.recycle())
}

enum Action {
    DisallowIntercept,
    LongPress,
}

struct ForwardingAction {
    owner: Weak<ForwardingListener>,
    same: Weak<Self>,
    token: CallbackToken,
    action: Action,
}

impl ForwardingAction {
    fn new(owner: Weak<ForwardingListener>, action: Action) -> Arc<Self> {
        Arc::new_cyclic(|same| Self {
            owner,
            same: same.clone(),
            token: CallbackToken::new(),
            action,
        })
    }
}

impl QueuedViewAction for ForwardingAction {
    fn callback_token(&self) -> CallbackToken {
        self.token
    }

    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        let owner = self.owner.upgrade();
        let source = owner
            .as_ref()
            .map(|owner| owner.source())
            .transpose()?
            .flatten();
        Ok(self.same.upgrade().map(|action| {
            QueuedActionRoot::new(action, source.map(|source| source.source_lease()))
        }))
    }

    unsafe fn run(&self) -> Result<()> {
        if let Some(owner) = self.owner.upgrade() {
            if let Some(source) = owner.source()? {
                match self.action {
                    Action::DisallowIntercept => unsafe { disallow_parent(&source, false)? },
                    Action::LongPress => unsafe { owner.on_long_press(&source)? },
                }
            }
        }
        Ok(())
    }
}
