// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/navigationbar/NavBarHelper.java
// Copyright (C) 2021 The Android Open Source Project

//! NavBarHelper's MAIN-owned display state, shared by the active navigation windows.
use crate::{
    concurrency::executor_impl::{ExecutorImpl, Runnable},
    keyguard_view_mediator::KeyguardViewController,
    navigation_bar::EdgeInsets,
    navigation_bar_controller::{NavigationBarComponentFactory, WindowProviders},
    navigation_bar_inflater_view::GESTURAL_MODE,
    navigation_bar_lifecycle::NavigationBarPolicy,
    navigation_mode_controller::NavigationModeController,
    shade_expansion_state_manager::{PanelState, ShadeExpansionStateManager},
    status_bar_keyguard_view_manager::StatusBarKeyguardViewManager,
};
use binder::{BinderFeatures, SpIBinder, StatusCode, WpIBinder};
use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION};
use native_application_abi::SourceBinding;
use native_binder_constructor_sdk::{BinderImplementation, TransactionMetadata, new_attached_rooted};
use native_context_sdk::{Context, Error, PowerManager};
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk::null_pointer_failure;
use native_window_manager_service_sdk::navigation_watchers as wm;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Weak, atomic::{AtomicBool, Ordering}},
};

pub(crate) struct BasicNavigationBarFactory {
    pub keyguard: Weak<StatusBarKeyguardViewManager>,
    pub modes: Arc<NavigationModeController>,
    pub shade: Arc<ShadeExpansionStateManager>,
}

impl NavigationBarComponentFactory for BasicNavigationBarFactory {
    fn providers(&self, _display: i32, context: &Context) -> Result<WindowProviders, CallbackFailure> {
        let power = context.power_manager().map_err(Error::into_callback_failure)?
            .ok_or_else(null_pointer_failure)?;
        let policy = BasicWindowPolicy {
            keyguard: self.keyguard.clone(),
            modes: self.modes.clone(),
            shade: self.shade.clone(),
            power,
        };
        Ok(WindowProviders { policy: Rc::new(policy), button_callbacks: None })
    }
}

/// Awake Keyguard and navigation windows during L1 validation.
struct BasicWindowPolicy {
    keyguard: Weak<StatusBarKeyguardViewManager>,
    modes: Arc<NavigationModeController>,
    shade: Arc<ShadeExpansionStateManager>,
    power: PowerManager,
}

impl NavigationBarPolicy for BasicWindowPolicy {
    fn edge_insets(&self) -> Result<EdgeInsets, CallbackFailure> {
        // EdgeBackGestureHandler is enabled with its actual gesture consumer in L2.
        Ok(EdgeInsets { handling_gestures: false, button_forced_visible: false, widths: [0; 2] })
    }

    fn keyguard_nav_bar_visible(&self) -> Result<bool, CallbackFailure> {
        let keyguard = self.keyguard.upgrade().ok_or_else(null_pointer_failure)?;
        Ok(keyguard.basic_navigation_bar_visible(self.modes.interaction_mode()? == GESTURAL_MODE))
    }

    fn is_ime_shown(&self, visibility: i32) -> Result<bool, CallbackFailure> {
        const IME_VISIBLE: i32 = 2;
        let keyguard = self.keyguard.upgrade().ok_or_else(null_pointer_failure)?;
        Ok(keyguard.ime_visible_on_shade()? || (!keyguard.is_showing() && visibility & IME_VISIBLE != 0))
    }

    fn ime_can_render_nav_buttons(&self) -> Result<bool, CallbackFailure> {
        // In this configuration SystemUI draws the buttons throughout the session.
        Ok(false)
    }

    fn shade_fully_expanded_and_not_collapsing(&self) -> Result<bool, CallbackFailure> {
        Ok(self.shade.panel_state() == PanelState::Open)
    }

    fn device_interactive(&self) -> Result<bool, CallbackFailure> {
        self.power.is_interactive().map_err(Error::into_callback_failure)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum DisplayEvent {
    Rotation(i32),
    WallpaperVisibility { visible: bool, display: i32 },
}

type Dispatch = dyn Fn(DisplayEvent) -> Result<(), CallbackFailure> + Send + Sync;

#[derive(Clone, Copy)]
enum Listener {
    Rotation,
    WallpaperVisibility,
}

impl Listener {
    fn descriptor(self) -> &'static str {
        match self {
            Self::Rotation => "android.view.IRotationWatcher",
            Self::WallpaperVisibility => "android.view.IWallpaperVisibilityListener",
        }
    }

    fn metadata(self) -> TransactionMetadata {
        let (method_name, trace_name) = match self {
            Self::Rotation => ("onRotationChanged", "AIDL::java::IRotationWatcher::onRotationChanged::server"),
            Self::WallpaperVisibility => ("onWallpaperVisibilityChanged",
                "AIDL::java::IWallpaperVisibilityListener::onWallpaperVisibilityChanged::server"),
        };
        TransactionMetadata { code: FIRST_CALL_TRANSACTION, method_name, trace_name }
    }

    fn binder(self, delivery: Arc<Delivery>, source: &SourceBinding) -> Result<SpIBinder, CallbackFailure> {
        let class = match self {
            Self::WallpaperVisibility => "com.android.systemui.navigationbar.NavBarHelper$2",
            Self::Rotation => "com.android.systemui.navigationbar.NavBarHelper$3",
        };
        let application = source.rooted().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        new_attached_rooted(Watcher { listener: self, delivery }, BinderFeatures::default(),
            &application, self.descriptor(), class, &[self.metadata()])
    }
}

struct Delivery {
    main: Arc<ExecutorImpl>,
    dispatch: Arc<Dispatch>,
    registered: AtomicBool,
}

struct Watcher {
    listener: Listener,
    delivery: Arc<Delivery>,
}

impl BinderImplementation for Watcher {
    fn on_transact(&self, code: u32, input: &BorrowedParcel<'_>,
        _reply: &mut BorrowedParcel<'_>) -> Result<Result<(), StatusCode>, CallbackFailure> {
        if code != FIRST_CALL_TRANSACTION {
            return Ok(Err(StatusCode::UNKNOWN_TRANSACTION));
        }
        let event = match self.listener {
            Listener::Rotation => DisplayEvent::Rotation(input.read::<i32>()
                .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?),
            Listener::WallpaperVisibility => {
                let visible = input.read::<bool>()
                    .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
                let display = input.read::<i32>()
                    .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
                DisplayEvent::WallpaperVisibility { visible, display }
            }
        };
        native_binder_failure_sdk::enforce_no_data_avail(input)?;

        // Binder's own reference and queued message each independently root the
        // actual Application. Old registrations can finish without calling a new bar.
        let delivery = self.delivery.clone();
        let work = Runnable::new(move || {
            if delivery.registered.load(Ordering::Acquire) {
                (delivery.dispatch)(event)?;
            }
            Ok(())
        });
        self.delivery.main.post_callback(work, matches!(event, DisplayEvent::Rotation(_)))?;
        Ok(Ok(()))
    }
}

struct Registration {
    delivery: Arc<Delivery>,
    wallpaper: WpIBinder,
    rotation: WpIBinder,
}

impl Registration {
    fn unregister(self, default_display: i32) -> Result<(), CallbackFailure> {
        self.delivery.registered.store(false, Ordering::Release);
        let rotation = if let Some(mut binder) = self.rotation.promote() {
            watcher_exception(wm::remove_rotation_watcher(&mut binder), "Failed to unregister rotation watcher")
                .map(|_| ())
        } else {
            Ok(())
        };
        let wallpaper = if let Some(mut binder) = self.wallpaper.promote() {
            watcher_exception(wm::unregister_wallpaper_visibility_listener(&mut binder, default_display),
                "Failed to unregister wallpaper visibility listener").map(|_| ())
        } else {
            Ok(())
        };
        rotation.and(wallpaper)
    }
}

/// Display members of the one original NavBarHelper. The current observed
/// values survive a navigation window recreation, as on Android.
pub(crate) struct DisplayState {
    default_display: i32,
    visible: Cell<bool>,
    rotation: Cell<i32>,
    registration: RefCell<Option<Registration>>,
    main: Arc<ExecutorImpl>,
    source: SourceBinding,
    dispatch: Arc<Dispatch>,
}

impl DisplayState {
    pub(crate) fn new(default_display: i32, main: Arc<ExecutorImpl>, source: SourceBinding,
        dispatch: Arc<Dispatch>) -> Self {
        Self {
            default_display, visible: Cell::new(false), rotation: Cell::new(0),
            registration: RefCell::new(None), main, source, dispatch,
        }
    }

    pub(crate) fn start(&self) -> Result<(), CallbackFailure> {
        if self.registration.borrow().is_some() {
            return Ok(());
        }
        let delivery = Arc::new(Delivery { main: self.main.clone(), dispatch: self.dispatch.clone(),
            registered: AtomicBool::new(true) });
        // Rotation registration returns the current rotation, which the
        // original NavBarHelper ignores in favor of its posted notifications.
        let mut rotation = Listener::Rotation.binder(delivery.clone(), &self.source)?;
        let mut wallpaper = Listener::WallpaperVisibility.binder(delivery.clone(), &self.source)?;
        let registration = Registration {
            delivery, wallpaper: wallpaper.downgrade(), rotation: rotation.downgrade(),
        };
        let result = (|| {
            watcher_exception(wm::watch_rotation(&mut rotation, self.default_display),
                "Failed to register rotation watcher")?;
            if let Some(visible) = watcher_exception(
                wm::register_wallpaper_visibility_listener(&mut wallpaper, self.default_display),
                "Failed to register wallpaper visibility listener",
            )? {
                self.visible.set(visible);
            }
            Ok(())
        })();
        if let Err(failure) = result {
            if let Err(cleanup) = registration.unregister(self.default_display) {
                native_log_output::warning_record(native_log_output::MAIN, "NavBarHelper",
                    &format!("Display watcher cleanup failed: {cleanup}"));
            }
            return Err(failure);
        }
        self.registration.replace(Some(registration));
        Ok(())
    }

    pub(crate) fn stop(&self) -> Result<(), CallbackFailure> {
        let registration = self.registration.borrow_mut().take();
        registration.map_or(Ok(()), |value| value.unregister(self.default_display))
    }

    pub(crate) fn update(&self, event: DisplayEvent) {
        match event {
            DisplayEvent::Rotation(rotation) => self.rotation.set(rotation),
            DisplayEvent::WallpaperVisibility { visible, .. } => self.visible.set(visible),
        }
    }

    pub(crate) fn initial(&self) -> [DisplayEvent; 2] {
        [
            DisplayEvent::WallpaperVisibility { visible: self.visible.get(), display: self.default_display },
            DisplayEvent::Rotation(self.rotation.get()),
        ]
    }
}

fn watcher_exception<T>(result: Result<T, CallbackFailure>, message: &str)
    -> Result<Option<T>, CallbackFailure> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(failure) if native_throwable_sdk::borrowed_readout(&failure)
            .is_some_and(|readout| readout.operations.runtime_exception)
            || native_binder_failure_sdk::is_remote_callback_failure(&failure) => {
            native_log_output::warning_record(native_log_output::MAIN, "NavBarHelper",
                &format!("{message}: {failure}"));
            Ok(None)
        }
        Err(failure) => Err(failure),
    }
}
