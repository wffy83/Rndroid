// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ATMS-owned BackNavigationController's constructor and reached WMS-binding edge.

use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use std::sync::{Arc, Mutex, Weak};

static PREDICTIVE_BACK_CLASS_PROPERTY: Mutex<Option<Result<bool, String>>> = Mutex::new(None);

fn predictive_back_enabled() -> Result<bool, String> {
    let mut property = PREDICTIVE_BACK_CLASS_PROPERTY
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(previous) = property.as_ref() {
        return previous.clone();
    }
    let result = native_framework::native_system_properties::get_boolean("persist.wm.debug.predictive_back", true)
        .map_err(|error| error.to_string());
    *property = Some(result.clone());
    result
}

/// The same WMS instance passed to original BackNavigationController.setWindowManager.
/// Its resolved resource is read synchronously at that call, never at WMS construction.
pub trait ActivityTaskBackNavigationWindowManager: Send + Sync + 'static {
    /// Read `config_predictShowStartingSurface` from this WMS instance's live Context Resources.
    fn predict_show_starting_surface(&self) -> Result<bool, String>;
}

#[allow(dead_code)]
struct NavigationMonitor {
    navigating_window: Option<u64>,
    observer: Option<u64>,
}

#[allow(dead_code)]
struct AnimationHandler {
    window_manager: Arc<dyn ActivityTaskBackNavigationWindowManager>,
    show_windowless_surface: bool,
    composed: bool,
    wait_transition: bool,
    switch_type: i32,
    back_animation_in_progress: bool,
}

#[allow(dead_code)]
pub(in crate::native_activity_task_manager) struct BackNavigationController {
    service: Mutex<Weak<ActivityTaskManagerAuthority>>,
    predictive_back_enabled: bool,
    navigation_monitor: Mutex<NavigationMonitor>,
    window_manager: Mutex<Option<Arc<dyn ActivityTaskBackNavigationWindowManager>>>,
    animation_handler: Mutex<Option<AnimationHandler>>,
    show_wallpaper: std::sync::atomic::AtomicBool,
}

impl BackNavigationController {
    pub(in crate::native_activity_task_manager) fn is_monitoring_transition(&self) -> Result<bool,
        native_framework::native_handler_runtime::CallbackFailure> {
        let composed = self.animation_handler.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?.composed;
        if composed { return Ok(true); }
        let monitor = self.navigation_monitor.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(monitor.navigating_window.is_some() && monitor.observer.is_some())
    }
    pub(in crate::native_activity_task_manager) fn construct() -> Result<Self, String> {
        Ok(Self {
            service: Mutex::new(Weak::new()),
            predictive_back_enabled: predictive_back_enabled()?,
            navigation_monitor: Mutex::new(NavigationMonitor {
                navigating_window: None,
                observer: None,
            }),
            window_manager: Mutex::new(None),
            animation_handler: Mutex::new(None),
            show_wallpaper: std::sync::atomic::AtomicBool::new(false),
        })
    }

    pub(in crate::native_activity_task_manager) fn bind_service(&self, service: Weak<ActivityTaskManagerAuthority>) {
        *self
            .service
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = service;
    }

    /// Called only by ATMS.setWindowManager after Root.setWindowManager, under the one global
    /// monitor. Java first assigns mWindowManagerService, then constructs AnimationHandler and
    /// reads its WMS Context resource; a failed read must not roll the assignment back.
    pub(in crate::native_activity_task_manager) fn set_window_manager(
        &self,
        window_manager: Arc<dyn ActivityTaskBackNavigationWindowManager>,
    ) -> Result<(), String> {
        *self
            .window_manager
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(Arc::clone(&window_manager));
        let show_windowless_surface = window_manager.predict_show_starting_surface()?;
        *self
            .animation_handler
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(AnimationHandler {
            window_manager,
            show_windowless_surface,
            composed: false,
            wait_transition: false,
            switch_type: 0,
            back_animation_in_progress: false,
        });
        Ok(())
    }

    /// Original onFocusChanged first delegates to NavigationMonitor. Its actual
    /// null navigating-window field makes atSameDisplay false before consulting
    /// observer or AnimationHandler; positive predictive-back is not synthesized.
    pub(in crate::native_activity_task_manager) fn on_focus_changed(&self,
        _window: Option<&dyn native_framework::native_window_container_token_client::WindowContainerIdentity>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let navigating = self.navigation_monitor.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).navigating_window;
        if navigating.is_none() { return Ok(()); }
        Err(native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "BackNavigationMonitor nonnull navigating-window/observer focus receiver is not paired")))
    }

    pub(in crate::native_activity_task_manager) fn start_animation_after_wallpaper_timeout(&self)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // This owner currently has no positive predictive-back producer. The
        // original startAnimation returns when its pending animation is absent.
        // Do not use that branch for a future active animation.
        self.check_animation_ready().map_err(|detail|
            native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::other(detail)))
    }

    pub(in crate::native_activity_task_manager) fn check_animation_ready(&self) -> Result<(), String> {
        let handler = self.animation_handler.lock()
            .map_err(|_| "BackNavigation animation handler lock poisoned".to_owned())?;
        match handler.as_ref() {
            Some(handler) if handler.back_animation_in_progress => Err(
                "BackNavigationController active-animation wallpaper readiness is unpaired".to_owned()),
            _ => Ok(()),
        }
    }
    pub(in crate::native_activity_task_manager) fn is_wallpaper_visible(&self) -> Result<bool,
        native_framework::native_handler_runtime::CallbackFailure> {
        let composed = self.animation_handler.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?.composed;
        if !composed || !self.show_wallpaper.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(false);
        }
        Err(native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "BackNavigation composed wallpaper AnimationHandler.isTarget receiver is not paired")))
    }
}
