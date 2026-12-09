// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WMS RemoteCallbackList registrations and six display notifications.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::{display_content::DisplayContent, wms_instance::WindowManagerService};
use native_framework::{native_display_window_listener::rect_set::RectArraySet,
    native_configuration::ConfigurationReference,
    native_display_window_listener::{Listener, CallFailure},
    native_handler_runtime::CallbackFailure,
    native_remote_callback_list::{RemoteCallbackList, BroadcastFailure},
    native_window_session_client::KeepClearRectList};
use std::sync::{Arc, Weak};

pub(in crate::window_manager) struct DisplayWindowListenerController {
    listeners: Arc<RemoteCallbackList>,
    service: Weak<WindowManagerService>,
}
impl DisplayWindowListenerController {
    pub(in crate::window_manager) fn new(service: &Arc<WindowManagerService>) -> Arc<Self> {
        let listeners = RemoteCallbackList::new();
        Arc::new(Self { listeners, service: Arc::downgrade(service) })
    }
    pub(in crate::window_manager) fn register_listener(&self, listener: Option<Arc<Listener>>)
        -> Result<Vec<i32>, CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "WMS released before registerDisplayWindowListener"))?;
        service.global_lock_for_animator()?.with_lock(|| {
            let listener = listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let binder = listener.as_binder()?;
            // The original register boolean is ignored, including dead peer registration.
            // The cookie is the same IInterface, not a second callback registry.
            self.listeners.register_with_cookie(binder, Some(listener))
                .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
            let root = service.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
            let mut ids = Vec::new();
            for child in root.display_children_for_rotation().map_err(crate::window_manager::display_area::ordering_failure)?
                .into_iter().rev() {
                let display = child.display_content();
                ids.push(display.display_id_for_root());
            }
            Ok(ids)
        })
    }
    fn broadcast(&self, mut send: impl FnMut(&Listener) -> Result<(), CallFailure>)
        -> Result<(), CallbackFailure> {
        // finishBroadcast is NOT a finally in the original controller. Unchecked
        // exceptions keep the active broadcast and its original strong membership.
        let snapshot = self.listeners.begin_broadcast_explicit_typed().map_err(broadcast_failure)?;
        for index in 0..snapshot.callbacks().len() {
            let listener = snapshot.cookie(index).and_then(|cookie| cookie.downcast_ref::<Listener>())
                .ok_or_else(|| crate::window_manager::display_area::ordering_failure("DisplayWindow listener registration lacks its interface"))?;
            if let Err(failure) = send(listener) {
                if !failure.remote_exception { return Err(failure.original); }
            }
        }
        snapshot.finish_typed().map_err(broadcast_failure)
    }
    pub(in crate::window_manager) fn dispatch_display_added(&self, id: i32) -> Result<(), CallbackFailure> {
        self.broadcast(|listener| listener.on_display_added(id))
    }
    pub(in crate::window_manager) fn dispatch_display_changed(&self, content: &DisplayContent,
        configuration: &ConfigurationReference) -> Result<(), CallbackFailure> {
        if !content.is_in_display_hierarchy()? { return Ok(()); }
        self.broadcast(|listener| listener.on_display_configuration_changed(
            content.display_id_for_root(), Some(configuration.clone())))
    }
    // The protocol's real opposite direction is paired; removal/fixed rotation
    // authority remains at the original WMS lifecycle entry, not Shell callbacks.
    #[allow(dead_code)]
    pub(in crate::window_manager) fn dispatch_display_removed(&self, id: i32) -> Result<(), CallbackFailure> {
        self.broadcast(|listener| listener.on_display_removed(id))
    }
    pub(in crate::window_manager) fn dispatch_fixed_rotation_started(&self, id: i32, rotation: i32) -> Result<(), CallbackFailure> {
        self.broadcast(|listener| listener.on_fixed_rotation_started(id, rotation))
    }
    pub(in crate::window_manager) fn dispatch_fixed_rotation_finished(&self, id: i32) -> Result<(), CallbackFailure> {
        self.broadcast(|listener| listener.on_fixed_rotation_finished(id))
    }
    pub(in crate::window_manager) fn dispatch_keep_clear_areas_changed(&self, id: i32,
        restricted: &RectArraySet, unrestricted: &RectArraySet) -> Result<(), CallbackFailure> {
        self.broadcast(|listener| {
            // Original ArrayList(Collection) occurs separately for each listener,
            // retaining each Rect identity and nullable element in iteration order.
            let restricted = KeepClearRectList::from_elements(restricted.elements().map_err(CallFailure::local)?);
            let unrestricted = KeepClearRectList::from_elements(unrestricted.elements().map_err(CallFailure::local)?);
            listener.on_keep_clear_areas_changed(id, Some(restricted), Some(unrestricted))
        })
    }
}
fn broadcast_failure(failure: BroadcastFailure) -> CallbackFailure {
    match failure {
        BroadcastFailure::AlreadyBroadcasting | BroadcastFailure::NotBroadcasting =>
            native_throwable_sdk::illegal_state_message(Some(&failure.to_string().to_utf16_vec())),
        BroadcastFailure::LockPoisoned => CallbackFailure::new(failure),
    }
}
