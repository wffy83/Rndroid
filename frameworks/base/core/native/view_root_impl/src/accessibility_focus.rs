// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same Root's original accessibility-focus fields, attached-View descendant
//! clear and setView/failed-add/detach resets, with the real keep-clear producer.
//! Virtual-node/provider and enabled-event bodies remain explicit missing
//! positive branches; an absent current issuer never makes the fields constant.
use super::*;
use crate::native_rect::Rect;
use crate::native_window_session_client::KeepClearRectList;
use std::any::Any;

impl ViewRootImpl {
    pub(super) fn accessibility_focused_host(&self) -> Option<ViewBinding> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .accessibility_focused_host.clone()
    }

    pub(super) fn has_accessibility_focus_host(&self, view_identity: usize) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .accessibility_focused_host.as_ref().map_or(false, |host|
                Arc::as_ptr(host.inherited_view()) as usize == view_identity)
    }

    pub(super) unsafe fn clear_descendant_accessibility_focus_host(&self, ancestor_identity: usize)
        -> Result<(), CallbackFailure> {
        if let Some(host) = self.accessibility_focused_host() {
            let descendant = Self::is_view_descendant_of(host.inherited_view(), ancestor_identity)?;
            if descendant {
                // Preserve the actual captured allocation across source
                // acquisition and the View clear, including its CF/RETURN.
                // No Root storage guard covers either operation, and no
                // outward host source is installed into the resident Root.
                let host = host.rooted()?;
                host.view().clear_accessibility_focus()?;
            }
        }
        Ok(())
    }

    // Original ViewRootImpl.isViewDescendantOf, including equality before the
    // parent read and only ViewGroup parents thereafter. Identity is compared,
    // never dereferenced. Each storage loan ends before the next parent query.
    pub(super) fn is_view_descendant_of(child: &crate::native_view::View, ancestor_identity: usize)
        -> Result<bool, CallbackFailure> {
        if child as *const crate::native_view::View as usize == ancestor_identity { return Ok(true); }
        let mut parent = child.parent()?;
        while let Some(group) = parent.as_ref().and_then(|parent| parent.inherited_group()) {
            let view = group.view();
            if Arc::as_ptr(view) as usize == ancestor_identity { return Ok(true); }
            parent = view.parent()?;
        }
        Ok(false)
    }

    pub(super) unsafe fn clear_accessibility_focus_for_ancestor(&self, ancestor_identity: usize)
        -> Result<(), CallbackFailure> {
        // Do not turn the constructor's default null into policy. Query the
        // live same-Root member and preserve a non-descendant host unchanged.
        let host = self.accessibility_focused_host();
        if let Some(host) = host {
            if Self::is_view_descendant_of(host.inherited_view(), ancestor_identity)? {
                self.set_accessibility_focus(None, None)?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn set_accessibility_focus(&self, view: Option<&ViewReference>,
        node: Option<Arc<dyn Any + Send + Sync>>) -> Result<(), CallbackFailure> {
        let virtual_focus = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .accessibility_focused_virtual_view.is_some();
        if virtual_focus || node.is_some() {
            return Err(unpaired_focus("Root positive accessibility focus/provider clearing"));
        }
        // Original re-read after virtual-node clearing, before publishing the
        // new members. The current nonvirtual-node path must clear a different
        // old host even when view is null. No Root storage lock covers callbacks.
        if let Some(host) = self.accessibility_focused_host() {
            if !view.map_or(false, |view| Arc::ptr_eq(host.inherited_view(), view.view())) {
                host.inherited_view().clear_accessibility_focus_no_callbacks(64)?;
            }
        }
        let (old_host, old_node) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (std::mem::replace(&mut fields.accessibility_focused_host, view.map(ViewReference::inward_binding)),
                std::mem::replace(&mut fields.accessibility_focused_virtual_view, node))
        };
        drop((old_host, old_node));
        self.update_keep_clear_for_accessibility_focus_rect()?;
        if let Some(renderer) = self.current_renderer() { renderer.invalidate_root(); }
        Ok(())
    }

    pub(super) unsafe fn get_accessibility_focused_rect(&self, _bounds: &mut Rect) -> Result<bool, CallbackFailure> {
        let view = self.live_view()?;
        let context = view.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Original manager query comes before the host/null-attachment checks.
        let base = context.accessibility_constructor_context()?;
        let manager = crate::native_view::context_accessibility_manager(context.as_ref(), base)?;
        if !manager.is_enabled().map_err(native_binder_failure_sdk::status_to_callback_failure)? {
            return Ok(false);
        }
        if !crate::native_accessibility_manager::touch_exploration_enabled(manager.borrowed_instance_handle())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)? { return Ok(false); }
        let host = self.accessibility_focused_host();
        let host = match host { None => return Ok(false), Some(host) => host };
        if host.inherited_view().attach_info().is_none() { return Ok(false); }
        Err(unpaired_focus("Root attached accessibility-focused bounds/provider query"))
    }

    unsafe fn update_keep_clear_for_accessibility_focus_rect(&self) -> Result<(), CallbackFailure> {
        if !self.view_configuration.get().expect("original ViewConfiguration assigned")
            .prefer_keep_clear_for_focus_enabled() { return Ok(()); }
        let rect = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.keep_clear_accessibility_focus_rect.get_or_insert_with(||
                Arc::new(Mutex::new(Rect::default()))).clone()
        };
        // No Root/Rect field guard spans the actual Context/service call. The
        // selected null-host path leaves the original shared rect empty.
        let mut bounds = *rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !self.get_accessibility_focused_rect(&mut bounds)? { bounds = Rect::default(); }
        *rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = bounds;
        let message = native_message_client::Message::obtain();
        message.set_what(35);
        message.set_arg1(1);
        let _posted = message.send_to_handler(&self.outward_handler()?)?;
        Ok(())
    }

    pub(super) unsafe fn keep_clear_rects_changed(&self, accessibility_changed: bool)
        -> Result<(), CallbackFailure> {
        let restricted_changed = self.keep_clear_rects_tracker.compute_changes()?;
        let unrestricted_changed = self.unrestricted_keep_clear_rects_tracker.compute_changes()?;
        let has_view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.is_some();
        if (restricted_changed || unrestricted_changed || accessibility_changed) && has_view {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .has_pending_keep_clear_area_change = true;
            if !self.handler.has_messages(36, None) {
                let message = native_message_client::Message::obtain();
                message.set_what(36);
                let result = crate::native_message::send_to_handler_delayed(message.as_raw(),
                    self.outward_handler()?.into_owned_native_handle(), 100);
                let _posted = result.map_err(|failure| CallbackFailure::from_owned_handle(failure))?;
                self.report_keep_clear_areas_changed()?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn report_keep_clear_areas_changed(&self) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.has_pending_keep_clear_area_change || fields.view.is_none() { return Ok(()); }
            fields.has_pending_keep_clear_area_change = false;
        }
        let mut restricted = self.keep_clear_rects_tracker.last_computed_rects();
        let unrestricted = self.unrestricted_keep_clear_rects_tracker.last_computed_rects();
        let focus_rect = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keep_clear_accessibility_focus_rect.clone();
        if let Some(rect) = focus_rect {
            if !rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
                let mut copied = restricted.elements();
                copied.push(Some(rect));
                restricted = KeepClearRectList::from_elements(copied);
            }
        }
        let window = self.window.get().expect("original W assigned").as_binder();
        let result = self.window_session.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .report_keep_clear_areas_changed_status(Some(&window), Some(restricted), Some(unrestricted));
        match result {
            Ok(()) => Ok(()),
            Err(status) => {
                let failure = native_binder_failure_sdk::status_to_callback_failure(status);
                if native_binder_death::is_remote_callback_failure(&failure) {
                    Err(native_binder_death::remote_exception::rethrow_callback_failure_from_system_server(failure))
                } else { Err(failure) }
            },
        }
    }
}
fn unpaired_focus(operation: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, operation))
}
