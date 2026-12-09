// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ViewRootImpl.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ViewRootImpl lifecycle and its same WindowManagerGlobal facet.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::ViewRootImpl;
use native_handler_runtime::CallbackFailure;
use crate::native_window_manager_global_registry::WindowRoot;
use crate::native_window_manager_layout_params::WindowAttributesReference;
use std::sync::{Arc, atomic::Ordering::Relaxed};

impl WindowRoot for ViewRootImpl {
    unsafe fn get_view(&self) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure> {
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        view.map(|view| view.rooted()).transpose()
    }
    fn window_token(&self) -> binder::SpIBinder {
        self.window.get().expect("original W assigned").as_binder()
    }
    fn window_session(&self) -> Option<crate::native_window_session_client::WindowSession> {
        self.window_session.clone()
    }
    fn location(&self) -> CallbackFailure {
        self.location.get().expect("original Root location assigned").clone()
    }
    fn is_owner_thread(&self) -> bool {
        native_thread_client::Thread::current().as_ptr()
            == self.thread.get().expect("original creating Thread assigned").as_ptr()
    }
    fn stop_handler(&self) -> Result<native_handler_runtime::Handler, CallbackFailure> { self.outward_handler() }
    unsafe fn set_window_stopped(&self, stopped: bool) -> Result<(), CallbackFailure> {
        ViewRootImpl::set_window_stopped(self, stopped)
    }
    unsafe fn on_window_dismissed(&self) -> Result<(), CallbackFailure> {
        self.ime_focus_controller.get().expect("original focus controller assigned").on_window_dismissed()
    }
    unsafe fn die(&self, immediate: bool) -> Result<bool, CallbackFailure> {
        ViewRootImpl::die(self, immediate)
    }
    unsafe fn do_die(&self) -> Result<(), CallbackFailure> { ViewRootImpl::do_die(self) }
    unsafe fn set_layout_params(&self, attributes: &WindowAttributesReference, new_view: bool)
        -> Result<(), CallbackFailure> { ViewRootImpl::set_layout_params(self, attributes, new_view) }
    fn load_system_properties(&self) -> Result<(), CallbackFailure> {
        // Original loadSystemProperties creates a Runnable and posts to H. Its
        // producer may run on the system-property thread, not the Root UI owner.
        unsafe { ViewRootImpl::load_system_properties(self) }
    }
}

impl ViewRootImpl {
    pub(super) unsafe fn set_window_stopped(&self, stopped: bool) -> Result<(), CallbackFailure> {
        self.check_thread()?;
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.stopped == stopped { return Ok(()); }
            fields.stopped = stopped;
        }
        let renderer = self.current_renderer();
        if let Some(renderer) = renderer.as_ref() {
            let stopped = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).stopped;
            renderer.set_stopped(stopped);
        }
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).stopped {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .app_visibility_changed = true;
            self.schedule_traversals()?;
        } else {
            if let Some(renderer) = renderer {
                let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
                let view = view.map(|view| view.rooted()).transpose()?;
                renderer.destroy_hardware_resources(view.as_ref())?;
            }
            if self.surface.is_valid() {
                if self.has_taken_surface_holder() {
                    return Err(unpaired_resource("Root positive notifyHolderSurfaceDestroyed"));
                }
                self.notify_surface_state(2)?;
            }
            self.destroy_surface()?;
        }
        Ok(())
    }

    pub(super) fn has_taken_surface_holder(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).surface_holder.is_some()
    }

    pub(super) fn create_taken_surface_holder(&self) -> Result<(), CallbackFailure> {
        Err(unpaired_resource("Root positive TakenSurfaceHolder constructor/callback registration"))
    }

    pub(super) fn create_input_queue(&self) -> Result<(), CallbackFailure> {
        Err(unpaired_resource("Root positive InputQueue constructor/onInputQueueCreated"))
    }

    unsafe fn destroy_taken_input_queue(&self) -> Result<(), CallbackFailure> {
        let taken = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.input_queue_callback.is_some() && fields.input_queue.is_some()
        };
        if taken {
            // Do not clear the callback merely because the queue is absent,
            // or fake onInputQueueDestroyed/dispose for a future positive take.
            return Err(unpaired_resource("Root positive onInputQueueDestroyed/InputQueue.dispose"));
        }
        Ok(())
    }

    pub(super) unsafe fn finish_drawing(&self,
        transaction: Option<Arc<std::sync::Mutex<crate::native_surface_control_client::Transaction>>>, seq_id: i32)
        -> Result<(), CallbackFailure> {
        let session = self.window_session.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let window = self.window.get().expect("original W assigned").as_binder();
        // The original doDie caller, not this direct IWindowSession invocation,
        // chooses the RemoteException catch. Nullable postDrawTransaction stays null.
        self.window_diag("IWindowSession.finishDrawing.enter", format_args!(
            "seq_id={seq_id} transaction_present={}", transaction.is_some()), None);
        let result = session.finish_drawing_status(Some(&window), transaction, seq_id);
        match &result {
            Ok(()) => self.window_diag("IWindowSession.finishDrawing.return", format_args!(
                "seq_id={seq_id} ok=true"), None),
            Err(status) => self.window_diag("IWindowSession.finishDrawing.status", format_args!(
                "seq_id={seq_id} exception={:?} service={} transport={:?} local_lease={}",
                status.exception_code(), status.service_specific_error(), status.transaction_error(),
                status.local_exception().is_some()), None),
        }
        result.map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    unsafe fn finish_death_surface_sync(&self) -> Result<(), CallbackFailure> {
        let active = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .active_surface_sync_group.clone();
        if let Some(active) = active {
            active.mark_sync_ready()?;
            // Original normal-only assignment after the callback returns.
            let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .active_surface_sync_group.take();
            drop(previous);
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_pending_transactions {
            self.pending_transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner).apply();
        }
        Ok(())
    }

    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        // Original Object.toString for this concrete Root, using the identity
        // of the full allocation rather than a View, port or callback wrapper.
        let identity = self as *const Self as usize as u32;
        Ok(format!("android.view.ViewRootImpl@{identity:x}").to_utf16_vec())
    }

    pub(super) fn request_animators_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        let requestor: Arc<dyn std::any::Any + Send + Sync> = self.rooted();
        crate::native_animation_handler::AnimationHandler::request_animators_enabled(enabled, Some(&requestor))
    }

    pub(super) unsafe fn destroy_surface(&self) -> Result<(), CallbackFailure> {
        let bounds = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .bounds_layer.clone();
        if let Some(bounds) = bounds {
            bounds.release()?;
            let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .bounds_layer.take();
            drop(previous);
        }
        self.surface.release()?;
        self.surface_control.release()?;
        let blast = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .blast_buffer_queue.clone();
        if let Some(blast) = blast {
            blast.destroy()?;
            let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .blast_buffer_queue.take();
            drop(previous);
        }
        if let Some(renderer) = self.current_renderer() { renderer.set_surface_control(None, None)?; }
        Ok(())
    }

    pub(super) unsafe fn set_layout_params(&self, incoming: &WindowAttributesReference, new_view: bool)
        -> Result<(), CallbackFailure> {
        let _root = self.monitor.enter();
        let attrs = self.window_attributes.attributes();
        let incoming = incoming.attributes();
        let old_insets = *attrs.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let old_soft_input = attrs.soft_input_mode.load(Relaxed);
        let old_manual = attrs.has_manual_surface_insets.load(Relaxed);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .client_window_layout_flags = incoming.flags.load(Relaxed);
        let compat = attrs.private_flags.load(Relaxed) & 128;
        let system_ui = attrs.system_ui_visibility.load(Relaxed);
        let subtree_ui = attrs.subtree_system_ui_visibility.load(Relaxed);
        let appearance = attrs.insets_flags.appearance.load(Relaxed);
        let behavior = attrs.insets_flags.behavior.load(Relaxed);
        let controlled = attrs.private_flags.load(Relaxed) & ((1 << 26) | (1 << 27));
        let changes = attrs.copy_from(incoming)?;
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        if changes & (1 << 19) != 0 { attach.recompute_global_attributes.store(true, Relaxed); }
        if changes & 1 != 0 {
            attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .needs_update_light_center = true;
        }
        if attrs.package_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            *attrs.package_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                self.base_package_name.get().expect("original base package assigned").clone().map(Arc::from);
        }
        attrs.system_ui_visibility.store(system_ui, Relaxed);
        attrs.subtree_system_ui_visibility.store(subtree_ui, Relaxed);
        attrs.insets_flags.appearance.store(appearance, Relaxed);
        attrs.insets_flags.behavior.store(behavior, Relaxed);
        attrs.private_flags.fetch_or(compat | controlled | (1 << 25), Relaxed);
        if attrs.preserve_previous_surface_insets.load(Relaxed) {
            *attrs.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = old_insets;
            attrs.has_manual_surface_insets.store(old_manual, Relaxed);
        } else if *attrs.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner) != old_insets {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).needs_renderer_setup = true;
        }
        self.apply_keep_screen_on_flag(attrs);
        if new_view {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .soft_input_mode = incoming.soft_input_mode.load(Relaxed);
            self.request_layout()?;
        }
        if incoming.soft_input_mode.load(Relaxed) & 0xf0 == 0 {
            attrs.soft_input_mode.store((attrs.soft_input_mode.load(Relaxed) & !0xf0)
                | (old_soft_input & 0xf0), Relaxed);
        }
        if attrs.soft_input_mode.load(Relaxed) != old_soft_input { self.request_fit_system_windows()?; }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_attributes_changed = true;
        self.schedule_traversals()?;
        self.set_accessibility_window_attributes_if_needed()
    }

    fn apply_keep_screen_on_flag(&self, attrs: &crate::native_window_manager_layout_params::WindowAttributes) {
        let keep = self.attach_info.get().expect("original AttachInfo assigned")
            .fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keep_screen_on;
        if keep { attrs.flags.fetch_or(0x80, Relaxed); }
        else {
            let client = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .client_window_layout_flags;
            attrs.flags.store((attrs.flags.load(Relaxed) & !0x80) | (client & 0x80), Relaxed);
        }
    }

    pub(super) unsafe fn die(&self, immediate: bool) -> Result<bool, CallbackFailure> {
        self.window_diag("die.enter", format_args!("immediate={immediate}"), None);
        let result = (|| {
        if immediate && !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_traversal {
            self.do_die()?;
            return Ok(false);
        }
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_drawing {
            self.destroy_hardware_renderer()?;
        } else {
            // The actual original Root diagnostic, followed by the live title;
            // neither value is a constructor-time tag/attributes snapshot.
            let mut text = "Attempting to destroy the window while drawing!\n  window="
                .to_utf16_vec();
            text.extend(self.to_string_utf16()?);
            text.extend(", title=".encode_utf16());
            text.extend(self.window_attributes.attributes().get_title());
            let tag = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tag.clone();
            let _written = native_log_println::println_buffer(crate::native_log_output::MAIN, 6, &tag, &text);
        }
        let message = native_message_client::Message::obtain();
        message.set_what(3);
        let posted = message.send_to_handler(&self.outward_handler()?)?;
        self.window_diag("die.deferred", format_args!("message=MSG_DIE accepted={posted}"), None);
        Ok(true)
        })();
        self.window_diag("die.return", format_args!("deferred={:?}", result.as_ref().ok()), result.as_ref().err());
        result
    }

    pub(super) unsafe fn do_die(&self) -> Result<(), CallbackFailure> {
        self.window_diag("doDie.enter", format_args!(""), None);
        let result = (|| {
        self.check_thread()?;
        {
            let _root = self.monitor.enter();
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).removed {
                return Ok(());
            }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).removed = true;
            // Opt-in leak report (debug.native.lifetime): weak edges of this tree only.
            let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
            if let Some(view) = view {
                let attrs = self.window_attributes.attributes();
                let title = attrs.title.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                crate::native_view::leak_report::window_removed(format_args!("{}#{}@{:p}",
                    String::from_utf16_lossy(title.as_deref().unwrap_or_default()),
                    attrs.window_type.load(std::sync::atomic::Ordering::Relaxed), self), view.inherited_view());
            }
            self.on_back_invoked_dispatcher.get().expect("original dispatcher assigned").detach_from_window()?;
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added {
                self.dispatch_detached_from_window()?;
            }
            let (added, first) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.added, fields.first)
            };
            if added && !first {
                self.destroy_hardware_renderer()?;
                let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
                if let Some(view) = view {
                    let visibility = view.inherited_view().visibility();
                    let changed = {
                        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        fields.window_attributes_changed || fields.view_visibility != visibility
                    };
                    if changed {
                        let result = (|| {
                            if self.relayout_window(Some(&self.window_attributes), visibility, false)? & 1 != 0 {
                                self.finish_drawing(None, i32::MAX)?;
                            }
                            Ok::<_, CallbackFailure>(())
                        })();
                        match result {
                            Ok(()) => {},
                            Err(error) if native_binder_death::is_remote_callback_failure(&error) => {},
                            Err(error) => return Err(error),
                        }
                    }
                    self.destroy_surface()?;
                }
            }
            self.insets_controller.get().expect("original InsetsController assigned")
                .on_controls_changed(None)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added = false;
            let requestor: Arc<dyn std::any::Any + Send + Sync> = self.rooted();
            crate::native_animation_handler::AnimationHandler::remove_requestor(Some(&requestor))?;
        }
        // The original SurfaceSyncGroup/pending Transaction tail is paired
        // with its actual traversal producer, before same-instance removal.
        self.finish_death_surface_sync()?;
        self.window_diag("WMG.doRemoveView.enter", format_args!(""), None);
        let result = crate::native_window_manager_global_registry::WindowManagerGlobal::get_instance().do_remove_view(self);
        self.window_diag("WMG.doRemoveView.return", format_args!("ok={}", result.is_ok()), result.as_ref().err());
        result
        })();
        self.window_diag("doDie.return", format_args!("ok={}", result.is_ok()), result.as_ref().err());
        result
    }

    unsafe fn dispatch_detached_from_window(&self) -> Result<(), CallbackFailure> {
        self.window_diag("dispatchDetachedFromWindow.enter", format_args!(""), None);
        let result = (|| {
        let controller = self.insets_controller.get().expect("original InsetsController assigned");
        controller.on_window_focus_lost()?;
        let stage = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .first_input_stage.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        stage.on_detached_from_window()?;
        let attached = {
            let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
            view.as_ref().map_or(false, |view| view.inherited_view().attach_info().is_some())
        };
        if attached {
            let owned = self.rooted().owned()?;
            self.with_observer_read(&owned, |observer| observer.dispatch_on_window_attached_change(false))?;
            // Original mView is evaluated again after the VTO callback. It may
            // now be null or a different View; do not retain the old receiver.
            let host = self.live_view()?;
            host.with_read(|read| host.allocation()?.dispatch_detached_from_window(read))?;
        }
        self.ensure_no_accessibility_connection()?;
        self.ensure_no_direct_accessibility_connection()?;
        self.remove_send_window_content_changed_callback();
        self.destroy_hardware_renderer()?;
        self.set_accessibility_focus(None, None)?;
        controller.cancel_existing_animations()?;
        self.live_view()?.view().assign_parent(None)?;
        self.set_primary_view(None);
        self.set_attach_root_view(None);
        self.destroy_surface()?;
        self.destroy_taken_input_queue()?;
        let session = self.window_session.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let window = self.window.get().expect("original W assigned").as_binder();
        self.window_diag("IWindowSession.remove.enter", format_args!(""), None);
        match session.remove_status(Some(&window)) {
            Ok(()) => self.window_diag("IWindowSession.remove.return", format_args!("ok=true"), None),
            Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
                self.window_diag("IWindowSession.remove.remote_caught", format_args!(
                    "exception={:?} service={} transport={:?} local_lease={}", error.exception_code(),
                    error.service_specific_error(), error.transaction_error(), error.local_exception().is_some()), None);
            },
            Err(error) => {
                self.window_diag("IWindowSession.remove.status", format_args!(
                    "exception={:?} service={} transport={:?} local_lease={}", error.exception_code(),
                    error.service_specific_error(), error.transaction_error(), error.local_exception().is_some()), None);
                return Err(native_binder_failure_sdk::status_to_callback_failure(error));
            },
        }
        let receiver = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_receiver.clone();
        if let Some(receiver) = receiver {
            receiver.dispose()?;
            let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_receiver.take();
            drop(previous);
        }
        self.unregister_listeners()?;
        self.unschedule_traversals()
        })();
        self.window_diag("dispatchDetachedFromWindow.return", format_args!("ok={}", result.is_ok()), result.as_ref().err());
        result
    }
}
fn unpaired_resource(operation: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, operation))
}
