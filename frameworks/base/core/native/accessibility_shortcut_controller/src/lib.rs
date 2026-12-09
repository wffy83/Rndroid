// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 framework-internal AccessibilityShortcutController constructor/settings observation.
//! Policy retains this owner. Activation/UI paths beyond this constructor are not published.

use crate::native_content_runtime::{
    allocate_content_observer_id, ContentObserverChange, ContentObserverRegistration,
    NativeContentObserverTransport,
};
use crate::native_content_settings_client::NativeAccessibilityShortcutSettingsClient;
use crate::native_context_impl::NativeApplicationContext;
use native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, Weak};

mod ids {
    include!(concat!(
        env!("OUT_DIR"),
        "/accessibility_shortcut_resource_ids.rs"
    ));
}

/// The one Policy-owned shortcut controller, with two distinct original ContentObservers.
pub struct AccessibilityShortcutController {
    self_weak: Weak<Self>,
    context: NativeApplicationContext,
    settings: NativeAccessibilityShortcutSettingsClient,
    handler: Handler,
    target_sdk: i32,
    current_user: AtomicI32,
    setup_user: AtomicI32,
    enabled_on_lock_screen: AtomicBool,
    shortcut_enabled: AtomicBool,
    setup_observer: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    setup_registration: Mutex<Option<ContentObserverRegistration>>,
    settings_registration: Mutex<Option<ContentObserverRegistration>>,
}

impl AccessibilityShortcutController {
    /// Original constructor order: setup read/register, three shared-observer URI registers,
    /// then setCurrentUser/onSettingsChanged. The supplied Handler is `new Handler()` on the
    /// current Policy.init UiThread Looper, not Policy's later mHandler.
    pub fn new(
        context: NativeApplicationContext,
        handler: Handler,
        initial_user_id: i32,
        settings: NativeAccessibilityShortcutSettingsClient,
    ) -> Result<Arc<Self>, String> {
        let resolver = context.content_resolver()?;
        if !settings.matches_resolver(&resolver) {
            return Err(
                "AccessibilityShortcutController requires this Context's shared Settings resolver"
                    .into(),
            );
        }
        let target_sdk = context.application_target_sdk()?;
        let owner = Arc::new_cyclic(|weak| Self {
            self_weak: weak.clone(),
            context,
            settings,
            handler,
            target_sdk,
            current_user: AtomicI32::new(initial_user_id),
            setup_user: AtomicI32::new(initial_user_id),
            enabled_on_lock_screen: AtomicBool::new(false),
            shortcut_enabled: AtomicBool::new(false),
            setup_observer: Mutex::new(None),
            setup_registration: Mutex::new(None),
            settings_registration: Mutex::new(None),
        });
        owner.construct_setup_observer()?;
        owner.construct_settings_observer()?;
        owner.set_current_user(initial_user_id)?;
        Ok(owner)
    }

    fn construct_setup_observer(self: &Arc<Self>) -> Result<(), String> {
        // UserSetupCompleteObserver's constructor checks before registering.
        if !self
            .settings
            .user_setup_complete(self.setup_user.load(Ordering::Relaxed))?
        {
            self.register_setup_observer()?;
        }
        Ok(())
    }

    fn construct_settings_observer(self: &Arc<Self>) -> Result<(), String> {
        let weak = Arc::downgrade(self);
        let observer = Self::observer(&self.handler, move |change| {
            let Some(owner) = Weak::upgrade(&weak) else { return Ok(()); };
            if change.user_id == owner.current_user.load(Ordering::Relaxed) {
                owner.on_settings_changed()?;
            }
            Ok(())
        })?;
        let service = crate::native_content_adapter::framework_content_service()
            .map_err(|error| error.to_string())?;
        let registration =
            self.settings
                .register_shortcut_observers(service, observer, self.target_sdk)?;
        *self
            .settings_registration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = registration;
        Ok(())
    }

    fn observer(
        callback_handler: &Handler,
        callback: impl Fn(ContentObserverChange) -> Result<(), String> + Send + Sync + 'static,
    ) -> Result<Arc<NativeContentObserverTransport>, String> {
        NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(),
            HandlerExecutor::new(callback_handler),
            Arc::new(move |change| {
                callback(change).map_err(|error| {
                    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error))
                })
            }),
        )
        .map_err(|error| error.to_string())
    }

    fn register_setup_observer(&self) -> Result<(), String> {
        // ContentObserver.releaseContentObserver detaches the old transport on unregister;
        // getContentObserver makes a fresh Binder for this same logical observer on re-register.
        let weak = self.self_weak.clone();
        let observer = Self::observer(&self.handler, move |_change| {
            let Some(owner) = Weak::upgrade(&weak) else { return Ok(()); };
            owner.on_setup_changed()
        })?;
        let service = crate::native_content_adapter::framework_content_service()
            .map_err(|error| error.to_string())?;
        let registration = self.settings.register_setup_observer(
            service,
            observer.clone(),
            self.setup_user.load(Ordering::Relaxed),
            self.target_sdk,
        )?;
        *self
            .setup_observer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(observer);
        *self
            .setup_registration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = registration;
        Ok(())
    }

    fn unregister_setup_observer(&self) -> Result<(), String> {
        let registration = self
            .setup_registration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(registration) = registration {
            registration
                .unregister()
                .map_err(|error| error.to_string())?;
        }
        self.setup_observer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        Ok(())
    }

    fn on_setup_changed(&self) -> Result<(), String> {
        let user_id = self.setup_user.load(Ordering::Relaxed);
        if self.settings.user_setup_complete(user_id)? {
            self.unregister_setup_observer()?;
            self.set_empty_shortcut_target_if_needed(user_id)?;
        }
        Ok(())
    }

    fn set_empty_shortcut_target_if_needed(&self, user_id: i32) -> Result<(), String> {
        let package = self
            .context
            .package_manager()
            .map_err(|error| error.to_string())?
            .ok_or("AccessibilityShortcutController Context PackageManager is null")?;
        if package
            .has_system_feature(Some("android.software.leanback"), 0)
            .map_err(|error| error.to_string())?
        {
            return Ok(());
        }
        if self.settings.target(user_id)?.is_some() {
            return Ok(());
        }
        let default_target = self
            .context
            .system_context_string(ids::CONFIG_DEFAULTACCESSIBILITYSERVICE)?;
        let default_target = default_target.encode_utf16().collect::<Vec<_>>();
        let manager = self
            .context
            .accessibility_manager()
            .map_err(|error| error.to_string())?
            .ok_or("AccessibilityShortcutController Context AccessibilityManager is null")?;
        if !crate::native_accessibility_manager::enabled_service_matches(&manager, &default_target)
            .map_err(|error| error.to_string())? {
            self.settings.clear_target(user_id)?;
        }
        Ok(())
    }

    /// Original setCurrentUser: assign, read settings, then switch setup observer if needed.
    pub fn set_current_user(&self, user_id: i32) -> Result<(), String> {
        self.current_user.store(user_id, Ordering::Relaxed);
        self.on_settings_changed()?;
        if self.setup_user.load(Ordering::Relaxed) == user_id {
            return Ok(());
        }
        self.unregister_setup_observer()?;
        self.setup_user.store(user_id, Ordering::Relaxed);
        if !self.settings.user_setup_complete(user_id)? {
            self.register_setup_observer()?;
        }
        Ok(())
    }

    /// Original onSettingsChanged read/assignment order, including target resource fallback.
    pub fn on_settings_changed(&self) -> Result<(), String> {
        let user_id = self.current_user.load(Ordering::Relaxed);
        let target = match self.settings.target(user_id)? {
            Some(target) => target,
            None => self
                .context
                .system_context_string(ids::CONFIG_DEFAULTACCESSIBILITYSERVICE)?,
        };
        let has_target = !target.is_empty();
        let dialog = self.settings.dialog_shown(user_id)?;
        let lock_screen = self.settings.on_lock_screen(user_id, dialog)? == 1;
        self.enabled_on_lock_screen
            .store(lock_screen, Ordering::Relaxed);
        self.shortcut_enabled.store(has_target, Ordering::Relaxed);
        Ok(())
    }

    /// Original availability predicate, retained for Policy's later input consumer.
    pub fn is_available(&self, phone_locked: bool) -> bool {
        self.shortcut_enabled.load(Ordering::Relaxed)
            && (!phone_locked || self.enabled_on_lock_screen.load(Ordering::Relaxed))
    }
}
