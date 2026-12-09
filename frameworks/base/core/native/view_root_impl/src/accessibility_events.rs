// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ViewRoot content-change Runnable, including event ordering and release.
use super::ViewRootImpl;
use crate::{
    native_accessibility_manager::{self, event::{AccessibilityEvent, RECURRING_EVENT_DELAY_MILLIS, WINDOW_CONTENT_CHANGED}},
    native_message::RustMessageCallback,
    native_view::{View, ViewBinding, ViewReference},
};
use native_handler_runtime::{CallbackFailure, CallbackToken};
use std::sync::{Arc, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;

pub(super) struct WindowContentChanged {
    // Root / weak backedge / queued call on the original Handler / callback reclamation.
    callback: Arc<ContentChangedCallback>,
    // Original changed View / inward member / pending source / send, replacement or detach.
    source: Option<ViewBinding>,
    change_types: i32,
    action: Option<i32>,
    last_event_time: u64,
}

struct ContentChangedCallback {
    root: Weak<ViewRootImpl>,
    identity: CallbackToken,
}

impl RustMessageCallback for ContentChangedCallback {
    fn identity(&self) -> CallbackToken { self.identity }

    fn class_name_utf16(&self) -> Option<Vec<u16>> {
        Some(crate::native_view::declaration_name!(
            "android.view.ViewRootImpl$SendWindowContentChangedAccessibilityEvent").to_vec())
    }

    unsafe fn run(&self) -> Result<()> {
        if let Some(root) = self.root.upgrade() {
            unsafe { root.send_window_content_changed()?; }
        }
        Ok(())
    }
}

impl ViewRootImpl {
    pub(super) unsafe fn post_window_content_changed(
        &self, source: &ViewReference, change_type: i32,
    ) -> Result<()> {
        unsafe { self.check_thread()?; }
        let (previous, callback, last_event_time) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let event = fields.send_window_content_changed_callback.get_or_insert_with(|| {
                Box::new(WindowContentChanged {
                    callback: Arc::new(ContentChangedCallback {
                        root: self.same.clone(),
                        identity: CallbackToken::new(),
                    }),
                    source: None,
                    change_types: 0,
                    action: None,
                    last_event_time: 0,
                })
            });
            (event.source.clone(), event.callback.clone(), event.last_event_time)
        };
        let source = match &previous {
            Some(previous) => {
                let common = common_predecessor(previous.inherited_view(), source.view())?;
                let important = common.map(|common| common.self_or_important_accessibility_parent())
                    .transpose()?.flatten();
                match important {
                    Some(view) => view.reference()?.inward_binding(),
                    None => source.inward_binding(),
                }
            }
            None => source.inward_binding(),
        };
        let manager = self.accessibility.get().expect("original AccessibilityManager assigned");
        let action = unsafe { native_accessibility_manager::performing_action(manager.borrowed_instance_handle()) };
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let event = fields.send_window_content_changed_callback.as_mut()
                .expect("same Root content-change callback");
            if previous.is_some() {
                event.change_types |= change_type;
                if action != 0 {
                    event.action = Some(match event.action {
                        Some(pending) if pending != action => 0,
                        _ => action,
                    });
                }
            } else {
                event.change_types = change_type;
                if action != 0 { event.action = Some(action); }
            }
            event.source.replace(source)
        };
        drop(retired);
        if previous.is_some() { return Ok(()); }

        let elapsed = native_handler_runtime::uptime_millis().saturating_sub(last_event_time);
        if elapsed >= RECURRING_EVENT_DELAY_MILLIS {
            self.handler.remove_callbacks(callback.identity, None);
            return unsafe { self.send_window_content_changed() };
        }
        let delay = (RECURRING_EVENT_DELAY_MILLIS - elapsed) as i64;
        let handler = self.outward_handler()?;
        unsafe { crate::native_handler_post_sdk_owner::post_message_delayed(
            handler.into_owned_native_handle(), Some(callback), delay)?; }
        Ok(())
    }

    pub(super) unsafe fn flush_pending_window_content_changed(&self) -> Result<()> {
        let callback = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .send_window_content_changed_callback.as_ref()
            .filter(|event| event.source.is_some()).map(|event| event.callback.identity);
        if let Some(callback) = callback {
            self.handler.remove_callbacks(callback, None);
            unsafe { self.send_window_content_changed()?; }
        }
        Ok(())
    }

    pub(super) fn remove_send_window_content_changed_callback(&self) {
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .send_window_content_changed_callback.take();
        if let Some(event) = &retired {
            self.handler.remove_callbacks(event.callback.identity, None);
        }
        // Once this Root detaches there is no future sender for the removed source.
        drop(retired);
    }

    unsafe fn send_window_content_changed(&self) -> Result<()> {
        let pending = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.send_window_content_changed_callback.as_mut()
                .and_then(|event| event.source.take().map(|source| (source, event.change_types, event.action)))
        };
        let Some((source, change_types, action)) = pending else {
            crate::native_log_output::error_record(
                crate::native_log_output::MAIN, "ViewRootImpl", "Accessibility content change has no source");
            return Ok(());
        };
        let manager = self.accessibility.get().expect("original AccessibilityManager assigned");
        let enabled = manager.is_enabled().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(event) = &mut fields.send_window_content_changed_callback {
                event.last_event_time = if enabled { native_handler_runtime::uptime_millis() } else { 0 };
            }
        }
        let source = source.rooted()?;
        if enabled {
            let mut event = AccessibilityEvent::new(WINDOW_CONTENT_CHANGED);
            event.content_change_types = change_types;
            if let Some(action) = action { event.action = action; }
            unsafe { source.view().send_accessibility_event_unchecked(event)?; }
        }
        source.reset_subtree_accessibility_state_changed()?;
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(event) = &mut fields.send_window_content_changed_callback {
            event.change_types = 0;
            event.action = None;
        }
        Ok(())
    }
}

// Compare the two actual ancestor chains by depth. The original Looper is
// serialized and these parent field reads need no temporary View registry.
fn common_predecessor(first: &Arc<View>, second: &Arc<View>) -> Result<Option<Arc<View>>> {
    if Arc::ptr_eq(first, second) { return Ok(Some(first.clone())); }
    fn parent(view: &View) -> Result<Option<Arc<View>>> {
        Ok(view.parent()?.and_then(|parent| parent.field_view()))
    }
    fn depth(view: &Arc<View>) -> Result<usize> {
        let mut depth = 0;
        let mut node = view.clone();
        while let Some(above) = parent(&node)? {
            depth += 1;
            node = above;
        }
        Ok(depth)
    }
    let first_depth = depth(first)?;
    let second_depth = depth(second)?;
    let mut first = first.clone();
    let mut second = second.clone();
    for _ in second_depth..first_depth {
        let Some(above) = parent(&first)? else { return Ok(None); };
        first = above;
    }
    for _ in first_depth..second_depth {
        let Some(above) = parent(&second)? else { return Ok(None); };
        second = above;
    }
    while !Arc::ptr_eq(&first, &second) {
        let (Some(above_first), Some(above_second)) = (parent(&first)?, parent(&second)?) else {
            return Ok(None);
        };
        first = above_first;
        second = above_second;
    }
    Ok(Some(first))
}
