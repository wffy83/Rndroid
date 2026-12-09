// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same Root's hierarchy attributes and legacy LayoutParams compatibility.
//! The original mutable LayoutParams/AttachInfo are read again after callbacks.
use super::ViewRootImpl;
use native_handler_runtime::CallbackFailure;
use crate::native_window_manager_layout_params::WindowAttributes;
use std::sync::atomic::Ordering::Relaxed;

impl ViewRootImpl {
    unsafe fn schedule_system_ui_visibility_dispatch(&self) -> Result<(), CallbackFailure> {
        let dispatch = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.dispatched_system_ui_visibility != fields.compatible_visibility.global_visibility
        };
        if dispatch {
            self.handler.remove_messages(17);
            let message = native_message_client::Message::obtain();
            message.set_what(17);
            let _posted = message.send_to_handler(&self.outward_handler()?)?;
        }
        Ok(())
    }
    pub(super) unsafe fn collect_view_attributes(&self) -> Result<bool, CallbackFailure> {
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        if !attach.recompute_global_attributes.load(Relaxed) { return Ok(false); }
        attach.recompute_global_attributes.store(false, Relaxed);
        let old_screen_on = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keep_screen_on;
        attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keep_screen_on = false;
        attach.system_ui_visibility.store(0, Relaxed);
        attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .has_system_ui_listeners = false;
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = view.rooted()?;
        source.with_read(|read| {
            let receiver = source.allocation()?;
            crate::native_view::dispatch_collect_view_attributes(receiver.as_ref(), attach, 0, read)
        })?;
        let disabled = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .disabled_system_ui_visibility;
        attach.system_ui_visibility.fetch_and(!disabled, Relaxed);
        let params = self.window_attributes.attributes();
        let flags = params.flags.load(Relaxed);
        let mut implied = 0;
        if flags & 0x0400_0000 != 0 { implied |= 0x0100 | 0x0400; }
        if flags & 0x0800_0000 != 0 { implied |= 0x0100 | 0x0200; }
        attach.system_ui_visibility.fetch_or(implied, Relaxed);
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.compatible_visibility.global_visibility =
                (fields.compatible_visibility.global_visibility & !1)
                    | (attach.system_ui_visibility.load(Relaxed) & 1);
        }
        self.schedule_system_ui_visibility_dispatch()?;
        let keep_screen_on = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keep_screen_on;
        let system_ui = attach.system_ui_visibility.load(Relaxed);
        let listeners = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .has_system_ui_listeners;
        if keep_screen_on != old_screen_on
            || system_ui != params.subtree_system_ui_visibility.load(Relaxed)
            || listeners != params.has_system_ui_listeners.load(Relaxed) {
            if attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keep_screen_on {
                params.flags.fetch_or(0x80, Relaxed);
            } else {
                let flags = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .client_window_layout_flags;
                params.flags.store((params.flags.load(Relaxed) & !0x80) | (flags & 0x80), Relaxed);
            }
            params.subtree_system_ui_visibility.store(attach.system_ui_visibility.load(Relaxed), Relaxed);
            let listeners = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .has_system_ui_listeners;
            params.has_system_ui_listeners.store(listeners, Relaxed);
            let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .view.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let source = view.rooted()?;
            source.with_read(|read| source.allocation()?.dispatch_window_system_ui_visibility_changed(
                attach.system_ui_visibility.load(Relaxed), read))?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Original adjustLayoutParamsForCompatibility mutates flags before its
    /// FIT_INSETS_CONTROLLED early return, and the setters' private flag is
    /// cleared again only on the successful suffix.
    pub(super) fn adjust_layout_params_for_compatibility(params: &WindowAttributes) {
        let system_ui = params.system_ui_visibility.load(Relaxed)
            | params.subtree_system_ui_visibility.load(Relaxed);
        let flags = params.flags.load(Relaxed);
        let kind = params.window_type.load(Relaxed);
        let adjust = params.soft_input_mode.load(Relaxed) & 0xf0;
        if params.private_flags.load(Relaxed) & (1 << 26) == 0 {
            params.insets_flags.appearance.store(0, Relaxed);
            for (system_flag, appearance) in [(1, 4), (0x2000, 8), (0x10, 16)] {
                if system_ui & system_flag != 0 {
                    params.insets_flags.appearance.fetch_or(appearance, Relaxed);
                }
            }
        }
        if params.private_flags.load(Relaxed) & (1 << 27) == 0 {
            params.insets_flags.behavior.store(
                if system_ui & 0x1000 != 0 || flags & 0x0400 != 0 { 2 } else { 1 }, Relaxed);
        }
        params.private_flags.fetch_and(!(1 << 30), Relaxed);
        if params.private_flags.load(Relaxed) & (1 << 28) != 0 { return; }
        let mut types = params.fit_insets_types.load(Relaxed);
        let mut ignore_visibility = params.fit_insets_ignoring_visibility.load(Relaxed);
        if system_ui & 0x0400 != 0 || flags & 0x0100 != 0 || flags & 0x0400_0000 != 0 {
            types &= !1;
        }
        if system_ui & 0x0200 != 0 || flags & 0x0800_0000 != 0 { types &= !519; }
        if kind == 2005 || kind == 2003 { ignore_visibility = true; }
        else if types & 519 == 519 {
            if adjust == 0x10 { types |= 8; }
            else { params.private_flags.fetch_or(1 << 30, Relaxed); }
        }
        params.fit_insets_types.store(types, Relaxed);
        params.private_flags.fetch_or(1 << 28, Relaxed);
        params.fit_insets_ignoring_visibility.store(ignore_visibility, Relaxed);
        params.private_flags.fetch_or(1 << 28, Relaxed);
        params.private_flags.fetch_and(!(1 << 28), Relaxed);
    }

    pub(super) unsafe fn control_insets_for_compatibility(&self, params: &WindowAttributes)
        -> Result<(), CallbackFailure> {
        let system_ui = params.system_ui_visibility.load(Relaxed)
            | params.subtree_system_ui_visibility.load(Relaxed);
        let flags = params.flags.load(Relaxed);
        let match_parent = params.width.load(Relaxed) == -1 && params.height.load(Relaxed) == -1;
        let kind = params.window_type.load(Relaxed);
        let non_attached = (1..=99).contains(&kind);
        let hidden = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .types_hidden_by_flags;
        let status_hidden = system_ui & 4 != 0 || flags & 0x0400 != 0 && match_parent && non_attached;
        let nav_hidden = system_ui & 2 != 0;
        let mut hide = 0;
        let mut show = 0;
        if status_hidden && hidden & 1 == 0 { hide |= 1; }
        else if !status_hidden && hidden & 1 != 0 { show |= 1; }
        if nav_hidden && hidden & 2 == 0 { hide |= 2; }
        else if !nav_hidden && hidden & 2 != 0 { show |= 2; }
        let controller = self.insets_controller.get().expect("original InsetsController assigned");
        // These masks consist only of status/navigation bars, so the original
        // public overload's conditional IME token producer is not evaluated.
        if hide != 0 { controller.hide(hide, false, None)?; }
        if show != 0 { controller.show(show, false, None)?; }
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.types_hidden_by_flags |= hide;
        fields.types_hidden_by_flags &= !show;
        Ok(())
    }
}
