// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual InputReceiver/H6 focus delivery on the same Root/main queue. Future
//! press, pointer-capture and positive content-capture producers remain gaps;
//! constructor defaults do not stand in for the live focus callback.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;

pub(super) fn unpaired(body: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, body))
}
impl ViewRootImpl {
    unsafe fn focused_view_or_null(&self) -> Result<Option<ViewReference>, CallbackFailure> {
        let view = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view.clone();
        match view { Some(view) => view.rooted()?.find_focus(), None => Ok(None) }
    }

    pub(super) unsafe fn handle_window_focus_changed(&self) -> Result<(), CallbackFailure> {
        let has_focus = {
            let _original_monitor = self.monitor.enter();
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if !fields.window_focus_changed { return Ok(()); }
            fields.window_focus_changed = false;
            fields.upcoming_window_focus
        };
        let owned = self.rooted().owned()?;
        let controller = self.insets_controller.get().expect("original InsetsController assigned");
        if has_focus { controller.on_window_focus_gained(self.focused_view_or_null()?.is_some())?; }
        else { controller.on_window_focus_lost()?; }

        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).added {
            self.dispatch_focus_event(&owned, has_focus, false)?;
            self.ime_focus_controller.get().expect("original ImeFocusController assigned")
                .on_post_window_focus(self.focused_view_or_null()?.as_ref(), has_focus, &self.window_attributes)?;
            if has_focus {
                self.window_attributes.attributes().soft_input_mode.fetch_and(!0x100, Ordering::Relaxed);
                // Original re-read after callbacks, not the pre-dispatch View.
                let view = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view.clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
                let params = view.view().layout_params()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                match params {
                    crate::native_view::ViewLayoutParamsReference::Window(params) => {
                        params.attributes().soft_input_mode.fetch_and(!0x100, Ordering::Relaxed);
                    }
                    crate::native_view::ViewLayoutParamsReference::Group(_) => return Err(
                        native_throwable_sdk::class_cast_message(Some(&
                            "ViewGroup.LayoutParams cannot be cast to WindowManager.LayoutParams"
                                .to_utf16_vec()))),
                }
                self.maybe_fire_accessibility_window_state_changed_event()?;
                self.fire_accessibility_focus_event_if_has_focused_node()?;
            } else if self.fields.lock().unwrap_or_else(|e| e.into_inner()).pointer_capture {
                return Err(unpaired("Root active pointer-capture loss callback"));
            }
        }
        let stage = self.fields.lock().unwrap_or_else(|e| e.into_inner()).first_input_stage.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        stage.on_window_focus_changed(has_focus)?;
        if has_focus { self.handle_content_capture_flush()?; }
        Ok(())
    }

    pub(super) unsafe fn dispatch_focus_event(&self, owned: &RootOwned, has_focus: bool, fake_focus: bool) -> Result<(), CallbackFailure> {
        self.profile_rendering(has_focus)?;
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        if has_focus {
            if let Some(renderer) = self.current_renderer().filter(|_| self.surface.is_valid()) {
                self.fields.lock().unwrap_or_else(|e| e.into_inner()).full_redraw_needed = true;
                let insets = *self.window_attributes.attributes().surface_insets.lock().unwrap_or_else(|e| e.into_inner());
                let (width, height) = {
                    let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                    (fields.width, fields.height)
                };
                // Mature initialize/setSurface has no synchronous Surface OOR
                // producer. Preserve its actual owned failure, not a synthetic
                // OOR branch inferred only from the Java throws declaration.
                renderer.initialize_if_needed(width, height, attach, Some(&self.surface), Some(&insets))?;
            }
        }
        attach.has_window_focus.store(has_focus, Ordering::Relaxed);
        if !fake_focus {
            self.ime_focus_controller.get().expect("original ImeFocusController assigned")
                .on_pre_window_focus(has_focus, &self.window_attributes)?;
        }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).view.is_some() {
            attach.key_dispatch_state.reset();
            let view = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
            view.with_read(|read| view.allocation()?.dispatch_window_focus_changed_in_read(has_focus,read))?;
            self.with_observer_read(owned, |observer| observer.dispatch_on_window_focus_change(has_focus))?;
            if let Some(tooltip) = attach.tooltip_host()? {
                unsafe { tooltip.view().hide_tooltip()?; }
            }
        }
        Ok(())
    }

    pub(super) unsafe fn handle_window_touch_mode_changed(&self) -> Result<(), CallbackFailure> {
        let in_touch_mode = {
            let _original_monitor = self.monitor.enter();
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).upcoming_in_touch_mode
        };
        let owned = self.rooted().owned()?;
        self.ensure_touch_mode_locally(&owned, in_touch_mode).map(|_| ())
    }

    unsafe fn fire_accessibility_focus_event_if_has_focused_node(&self) -> Result<(), CallbackFailure> {
        let constructor = self.context.accessibility_constructor_context()?;
        if !crate::native_view::context_accessibility_manager(self.context.as_ref(), constructor)?.is_enabled()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)? {
            return Ok(());
        }
        let view = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
        let Some(focused) = view.find_focus()? else { return Ok(()); };
        if focused.view().requires_accessibility_node_provider_dispatch() {
            return Err(unpaired("Root focused virtual node/provider focus-event producer"));
        }
        focused.allocation()?.send_accessibility_event(crate::native_accessibility_manager::event::VIEW_FOCUSED)
    }

    unsafe fn handle_content_capture_flush(&self) -> Result<(), CallbackFailure> {
        const TRACE_VIEW: u64 = 1 << 3;
        if native_trace_client::is_tag_enabled(TRACE_VIEW) {
            native_trace_client::trace_begin(TRACE_VIEW, Some("flushContentCapture for ViewRootImpl"));
        }
        let result = (|| {
            if !self.is_content_capture_enabled()? { return Ok(()); }
            Err(unpaired("Root actual ContentCaptureManager.flush window entered"))
        })();
        native_trace_client::trace_end(TRACE_VIEW);
        result
    }
}
