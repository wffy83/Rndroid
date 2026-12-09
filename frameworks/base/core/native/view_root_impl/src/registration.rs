// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Root listener members and registerListeners/unregisterListeners.
//! Each outward delegate retains its complete enclosing Root, while the
//! resident inner-class member keeps only an inward edge to that same object.
use super::ViewRootImpl;
use crate::native_accessibility_manager::{self, AccessibilityStateChangeListener, WindowAttributes};
use crate::native_accessibility_manager::event::{VIEW_FOCUSED, WINDOW_STATE_CHANGED};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Weak, atomic::{AtomicI32, Ordering::Relaxed}};

pub(super) struct AccessibilityConnectionManager {
    root: Weak<ViewRootImpl>,
    pub(super) direct_connection_id: AtomicI32,
}
impl AccessibilityConnectionManager {
    pub(super) fn new(root: Weak<ViewRootImpl>) -> Self {
        Self { root, direct_connection_id: AtomicI32::new(-1) }
    }
    fn rooted(self: &Arc<Self>) -> Arc<dyn AccessibilityStateChangeListener> {
        Arc::new(RootedAccessibilityListener { manager: self.clone(),
            root: self.root.upgrade().expect("original enclosing Root registration") })
    }
}
struct RootedAccessibilityListener {
    manager: Arc<AccessibilityConnectionManager>,
    root: Arc<ViewRootImpl>,
}
impl AccessibilityStateChangeListener for RootedAccessibilityListener {
    fn identity(&self) -> usize { Arc::as_ptr(&self.manager) as usize }
    fn identity_hash(&self) -> i32 { ((self.identity() >> 3) & 0x7fff_ffff) as i32 }
    fn on_accessibility_state_changed(&self, enabled: bool) -> Result<(), CallbackFailure> {
        // The shared AccessibilityManager dispatches this delegate only on
        // the H selected by registerListeners, with the complete Root source.
        unsafe { self.root.on_accessibility_state_changed(enabled) }
    }
}

impl ViewRootImpl {
    pub(super) unsafe fn on_accessibility_state_changed(&self, enabled: bool)
        -> Result<(), CallbackFailure> {
        if enabled {
            self.ensure_accessibility_connection()?;
            self.set_accessibility_window_attributes_if_needed()?;
            if self.attach_info.get().expect("original AttachInfo assigned").has_window_focus.load(Relaxed) {
                let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
                if let Some(view) = view {
                    let view = view.rooted()?;
                    unsafe { view.allocation()?.send_accessibility_event(WINDOW_STATE_CHANGED)?; }
                    if let Some(focus) = view.find_focus()? {
                        if !Arc::ptr_eq(focus.view(), view.view()) {
                            unsafe { focus.allocation()?.send_accessibility_event(VIEW_FOCUSED)?; }
                        }
                    }
                }
            }
            Ok(())
        } else {
            self.ensure_no_accessibility_connection()?;
            let message = native_message_client::Message::obtain();
            message.set_what(21);
            let _posted = message.send_to_handler(&self.outward_handler()?)?;
            Ok(())
        }
    }

    pub(super) unsafe fn ensure_accessibility_connection(&self) -> Result<(), CallbackFailure> {
        if self.accessibility_window_id() != -1 { return Ok(()); }
        let window = self.window.get().expect("original IWindow assigned").as_binder();
        let leash = self.leash_token.get().expect("original window leash assigned");
        let manager = self.accessibility.get().expect("original AccessibilityManager assigned");
        let package = self.context.package_name()?;
        let connection = super::accessibility_connection::connection(self.same.clone());
        let id = unsafe { native_accessibility_manager::add_interaction_connection(
            manager.borrowed_instance_handle(), &window, leash, &connection, package.as_deref())? };
        self.set_accessibility_window_id(id);
        Ok(())
    }

    pub(super) unsafe fn set_accessibility_window_attributes_if_needed(&self)
        -> Result<(), CallbackFailure> {
        let window_id = self.accessibility_window_id();
        if window_id == -1 { return Ok(()); }
        let resources = unsafe { self.context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let locales = crate::native_system_resources::configuration_for_resources(&resources)?.locales()?;
        let attrs = self.window_attributes.attributes();
        let mut title = attrs.accessibility_title.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let kind = attrs.window_type.load(Relaxed);
        if title.as_ref().is_none_or(Vec::is_empty) && ((1000..=1999).contains(&kind) || kind == 2032) {
            let fallback = attrs.get_title();
            title = (!fallback.is_empty()).then_some(fallback);
        }
        let current = WindowAttributes { title, locales };
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.accessibility_window_attributes.as_deref() == Some(&current) { return Ok(()); }
            fields.accessibility_window_attributes = Some(Box::new(current.clone()));
        }
        let manager = self.accessibility.get().expect("original AccessibilityManager assigned");
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map(native_display_client::Display::id).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { native_accessibility_manager::set_window_attributes(
            manager.borrowed_instance_handle(), display, window_id, &current) }
    }

    pub(super) unsafe fn ensure_no_accessibility_connection(&self) -> Result<(), CallbackFailure> {
        if self.accessibility_window_id() == -1 { return Ok(()); }
        self.set_accessibility_window_id(-1);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).accessibility_window_attributes = None;
        let manager = self.accessibility.get().expect("original AccessibilityManager assigned");
        let window = self.window.get().expect("original IWindow assigned").as_binder();
        unsafe { native_accessibility_manager::remove_interaction_connection(manager.borrowed_instance_handle(), &window) }
    }

    fn accessibility_window_id(&self) -> i32 {
        self.attach_info.get().expect("original AttachInfo assigned")
            .fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).accessibility_window_id
    }

    fn set_accessibility_window_id(&self, id: i32) {
        self.attach_info.get().expect("original AttachInfo assigned")
            .fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).accessibility_window_id = id;
    }

    pub(super) unsafe fn ensure_no_direct_accessibility_connection(&self)
        -> Result<(), CallbackFailure> {
        if self.accessibility_connection_manager.direct_connection_id.load(Relaxed) == -1 {
            return Ok(());
        }
        Err(unpaired_accessibility("Root positive AccessibilityInteractionClient.removeConnection/notification"))
    }

    pub(super) unsafe fn register_listeners(&self) -> Result<(), CallbackFailure> {
        let accessibility = self.accessibility.get().expect("original AccessibilityManager assigned");
        let handler = self.outward_handler()?;
        crate::native_accessibility_manager::add_accessibility_state_listener(
            accessibility.borrowed_instance_handle(), self.accessibility_connection_manager.rooted(),
            Some(&handler));
        crate::native_accessibility_manager::add_high_contrast_listener(
            accessibility.borrowed_instance_handle(),
            self.high_contrast.get().expect("original high contrast manager assigned").rooted_listener(),
            Some(&handler));
        // Original getInstance is evaluated here; failed display registration
        // does not unregister either already-published Accessibility listener.
        crate::native_display_manager_global::global_instance()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .register_display_listener(self.display_listener.rooted(), Some(&handler), 7)
    }

    pub(super) unsafe fn unregister_listeners(&self) -> Result<(), CallbackFailure> {
        let accessibility = self.accessibility.get().expect("original AccessibilityManager assigned");
        let _removed = crate::native_accessibility_manager::remove_accessibility_state_listener(
            accessibility.borrowed_instance_handle(),
            Arc::as_ptr(&self.accessibility_connection_manager) as usize);
        crate::native_accessibility_manager::remove_high_contrast_listener(
            accessibility.borrowed_instance_handle(),
            Arc::as_ptr(self.high_contrast.get().expect("original high contrast manager assigned")) as usize);
        let listener = self.display_listener.rooted();
        crate::native_display_manager_global::global_instance()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .unregister_display_listener(&listener)
    }
}
fn unpaired_accessibility(operation: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, operation))
}
